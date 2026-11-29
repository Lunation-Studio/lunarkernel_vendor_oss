// SPDX-License-Identifier: GPL-2.0

#![forbid(unsafe_code)]

//! The Xiaomi kshrink_slabd stock module rewritten in Rust.
//!
//! The behaviour follows the module in popsicle OS4.0.0.44.
//!
//! The popsicle rule uses `android_vh_shrink_slab_bypass` at the top of `shrink_slab()`:
//!
//! - direct reclaim of a foreground task (not kswapd, not the daemon, `oom_score_adj` 0) skips
//!   slab shrinking;
//! - otherwise, the first slab shrink more than 249 jiffies after the previous one (of anyone,
//!   the daemon included) skips it too and hands the request (gfp, node, memcg, priority) to the
//!   kernel thread `kshrink_slabd`, which runs `shrink_slab()` for it. A request that comes
//!   while one is pending is dropped (still skipped).
//!
//! The policy_affinity option selects the slab bypass and frequency-policy affinity rules of
//! the aurora stock module.

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicU32,
    AtomicU64,
    Ordering, //
};
use kernel::c_str;
use lunar::cgroup::{
    MemCgroup,
    MemCgroupRef, //
};
use lunar::cpumask::{
    CpuId,
    StackCpumask, //
};
use lunar::ffi::{
    c_int,
    c_uint, //
};
use lunar::kthread::{
    self,
    KThread,
    ThreadFn,
    Waker, //
};
use lunar::prelude::*;
use lunar::sync::Global;
#[cfg(not(CONFIG_LUNAR_XIAOMI_KSHRINK_SLABD_POLICY_AFFINITY))]
use lunar::task::CurrentExt;
use lunar::vendor_hook::Registration;
use lunar::{
    cpu,
    task, //
};

lunar::module! {
    type: KshrinkSlabd,
    name: "kshrink_slabd",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi asynchronous slab shrinking (foreground reclaim skips slab, a kthread shrinks it), in Rust",
    license: "GPL",
}

/// A shrink more than this many jiffies after the previous one goes to the daemon. The stock
/// module compares with the constant (one second at the CONFIG_HZ=250 of GKI arm64).
const QUIET_JIFFIES: u64 = 249;

/// Request slot states.
const IDLE: u32 = 0;
/// A hook is filling the slot (only this rewrite has it: the stock module fills the slot without
/// any lock, so two CPUs could interleave their fields).
const FILLING: u32 = 1;
/// The slot holds a request for the daemon.
const QUEUED: u32 = 2;

/// Shared by the hook and the daemon. The stock module keeps the same values in globals.
struct Daemon {
    /// The daemon is running and its PID is known (the stock `async_shrink_slabd_setup`).
    setup: AtomicBool,
    /// The daemon's PID; its own `shrink_slab()` calls are never skipped.
    pid: AtomicI32,
    /// Counted wake handle, published before setup and cleared after hook/thread teardown.
    task: Global<Option<Waker>>,
    /// `jiffies` at the previous slab shrink that got past the foreground check.
    prev_jiffies: AtomicU64,
    /// [`IDLE`], [`FILLING`] or [`QUEUED`].
    state: AtomicU32,
    gfp: AtomicU32,
    nid: AtomicI32,
    /// Holds a css reference while [`QUEUED`] (the stock module takes none in the hook).
    memcg: Global<Option<MemCgroupRef>>,
    priority: AtomicI32,
    /// The affinity that avoids the biggest CPUs has been set.
    bound: AtomicBool,
}

static DAEMON: Daemon = Daemon {
    setup: AtomicBool::new(false),
    pid: AtomicI32::new(0),
    task: Global::new(None),
    prev_jiffies: AtomicU64::new(0),
    state: AtomicU32::new(IDLE),
    gfp: AtomicU32::new(0),
    nid: AtomicI32::new(0),
    memcg: Global::new(None),
    priority: AtomicI32::new(0),
    bound: AtomicBool::new(false),
};

impl Daemon {
    /// The popsicle shrink_slab bypass decision, in stock check order.
    /// Returns whether to skip shrinking and whether to queue the daemon.
    #[cfg(not(CONFIG_LUNAR_XIAOMI_KSHRINK_SLABD_POLICY_AFFINITY))]
    fn should_bypass(&self) -> (bool, bool) {
        let current = task::current();
        let pid = task::current_pid();
        if !current.is_kswapd()
            && pid != self.pid.load(Ordering::Relaxed)
            && current.leader_oom_score_adj() == 0
        {
            return (true, false);
        }
        if !self.setup.load(Ordering::Acquire) {
            return (false, false);
        }
        let now = lunar::time::jiffies64();
        let old = self.prev_jiffies.swap(now, Ordering::Relaxed);
        if pid == self.pid.load(Ordering::Relaxed) || now.wrapping_sub(old) <= QUIET_JIFFIES {
            return (false, false);
        }
        (true, true)
    }

    /// Hands a request to the daemon unless one is pending.
    fn queue(&self, gfp: c_uint, nid: c_int, memcg: Option<&MemCgroup>, priority: c_int) {
        if self
            .state
            .compare_exchange(IDLE, FILLING, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return;
        }
        // FILLING grants this producer ownership. Release both guards before QUEUED: the
        // daemon may immediately consume the slot and a new producer may then take it.
        *self.memcg.try_lock().expect("FILLING owns the memcg slot") =
            memcg.map(MemCgroup::to_owned);
        let task = self
            .task
            .try_lock()
            .expect("FILLING owns the wake handle")
            .clone();
        self.gfp.store(gfp, Ordering::Relaxed);
        self.nid.store(nid, Ordering::Relaxed);
        self.priority.store(priority, Ordering::Relaxed);
        self.state.store(QUEUED, Ordering::Release);
        if let Some(task) = task {
            task.wake_up();
        }
    }

    /// Runs the queued request and frees the slot.
    fn shrink(&self) {
        // QUEUED/Acquire grants the sole daemon ownership until IDLE/Release. Drop the
        // guard before reclaim, which reenters the hook on this thread.
        let memcg = self
            .memcg
            .try_lock()
            .expect("QUEUED owns the memcg slot")
            .take();
        // Errors still release the request and return to IDLE. The !NUMA dependency
        // excludes ENODEV, and the reclaim hook supplies a valid node and priority,
        // so this error path is unreachable on supported configurations.
        let _ = lunar::mm::shrink_slab(
            self.gfp.load(Ordering::Relaxed),
            self.nid.load(Ordering::Relaxed),
            memcg.as_ref().map(MemCgroupRef::as_memcg),
            self.priority.load(Ordering::Relaxed),
        );
        drop(memcg);
        self.state.store(IDLE, Ordering::Release);
    }
}

/// The stock capacity rule with stack masks and the relaxed online snapshot.
#[cfg(not(CONFIG_LUNAR_XIAOMI_KSHRINK_SLABD_POLICY_AFFINITY))]
fn avoid_big_cpus() -> bool {
    let mut max = 0;
    let mut big = StackCpumask::new_zero();
    let mut allowed = StackCpumask::new_zero();
    for cpu in cpu::possible_cpus() {
        let cap = cpu::capacity(cpu);
        if cap > max {
            max = cap;
            big = StackCpumask::new_zero();
        }
        if cap == max {
            big.set(CpuId::from_u32(cpu).expect("possible CPU is in range"));
        }
    }
    cpu::copy_online_mask_relaxed(&mut allowed);
    for cpu in cpu::possible_cpus() {
        let cpu = CpuId::from_u32(cpu).expect("possible CPU is in range");
        if big.test(cpu) {
            allowed.clear(cpu);
        }
    }
    if allowed.empty() {
        return false;
    }
    // The original code marks this attempt complete even if set_cpus_allowed_ptr fails.
    let _ = cpu::set_current_affinity(&allowed);
    true
}

impl ThreadFn for Daemon {
    /// `kshrink_slabd_func`.
    fn run(&self, ctx: &kthread::Context) -> i32 {
        ctx.set_reclaim_flags(true);
        ctx.set_freezable();
        loop {
            ctx.wait_freezable(|| self.state.load(Ordering::Acquire) == QUEUED);
            if ctx.should_stop() {
                break;
            }
            if !self.bound.load(Ordering::Relaxed) && avoid_big_cpus() {
                self.bound.store(true, Ordering::Relaxed);
            }
            self.shrink();
        }
        // A request still queued is dropped by `KshrinkSlabd::drop` once the thread is gone (the
        // thread function does not run at all when it is stopped before it starts).
        ctx.set_reclaim_flags(false);
        0
    }
}

lunar::vendor_hook! {
    /// `android_vh_shrink_slab_bypass(gfp_t gfp_mask, int nid, struct mem_cgroup *memcg,
    /// int priority, bool *bypass)`.
    struct ShrinkSlabBypass: android_vh_shrink_slab_bypass as kss_shrink_slab_bypass(
        daemon: &Daemon,
        gfp,
        nid,
        memcg,
        priority,
        bypass,
    ) => on_shrink_slab_bypass;
}

fn on_shrink_slab_bypass(
    daemon: &Daemon,
    gfp: lunar::bindings::gfp_t,
    nid: lunar::ffi::c_int,
    memcg: Option<&lunar::cgroup::MemCgroup>,
    priority: lunar::ffi::c_int,
    bypass: &mut bool,
) {
    let (skip, queue) = daemon.should_bypass();
    *bypass = skip;
    if queue {
        daemon.queue(gfp, nid, memcg, priority);
    }
}

/// Both are `Some` until [`Drop`], which takes them down in order.
struct KshrinkSlabd {
    hook: Option<Registration<ShrinkSlabBypass>>,
    thread: Option<KThread<Daemon>>,
}

impl kernel::Module for KshrinkSlabd {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        // The stock module registers the hook first and starts the thread after; starting the
        // thread first leaves out the window in which the hook skipped foreground reclaim with
        // no daemon (and a failed thread start no longer leaves the hook registered).
        let thread = KThread::new_static(c_str!("kshrink_slabd"), &DAEMON)
            .inspect_err(|_| pr_err!("shrink_async: Failed to start shrink_slabd on node 0.\n"))?;
        DAEMON.pid.store(thread.pid(), Ordering::Relaxed);
        *DAEMON.task.try_lock().expect("init owns the wake handle") = Some(thread.waker());
        DAEMON.setup.store(true, Ordering::Release);

        let hook = Registration::<ShrinkSlabBypass>::new_static(&DAEMON).inspect_err(|e| {
            // Release the additional counted handle if init cannot publish the module.
            DAEMON
                .task
                .try_lock()
                .expect("init owns the wake handle")
                .take();
            pr_err!(
                "shrink_async: register_trace_android_vh_shrink_slab_bypass failed! ret={}\n",
                e.to_errno()
            )
        })?;
        Ok(KshrinkSlabd {
            hook: Some(hook),
            thread: Some(thread),
        })
    }
}

impl Drop for KshrinkSlabd {
    fn drop(&mut self) {
        // The hook first: no new requests, and no probe still filling the slot.
        drop(self.hook.take());
        if let Some(thread) = self.thread.take() {
            thread.stop();
        }
        // The thread is gone, so the slot is IDLE, or QUEUED with a request that never ran
        // (also when the thread was stopped before its function started); drop its reference.
        if DAEMON.state.load(Ordering::Acquire) == QUEUED {
            drop(
                DAEMON
                    .memcg
                    .try_lock()
                    .expect("teardown owns the slot")
                    .take(),
            );
            DAEMON.state.store(IDLE, Ordering::Relaxed);
        }
        DAEMON.setup.store(false, Ordering::Relaxed);
        DAEMON
            .task
            .try_lock()
            .expect("teardown owns the wake handle")
            .take();
        pr_info!("shrink_async: shrink_async exit succeed!\n");
    }
}

#[cfg(CONFIG_LUNAR_XIAOMI_KSHRINK_SLABD_POLICY_AFFINITY)]
impl Daemon {
    fn should_bypass(&self) -> (bool, bool) {
        let pid = task::current_pid();
        if !self.setup.load(Ordering::Acquire) {
            return (false, false);
        }
        let now = lunar::time::jiffies64();
        let old = self.prev_jiffies.swap(now, Ordering::Relaxed);
        if pid == self.pid.load(Ordering::Relaxed) || now.wrapping_sub(old) <= QUIET_JIFFIES {
            return (false, false);
        }
        (true, true)
    }
}

#[cfg(CONFIG_LUNAR_XIAOMI_KSHRINK_SLABD_POLICY_AFFINITY)]
fn avoid_big_cpus() -> bool {
    let mut fastest = StackCpumask::new_zero();
    let mut allowed = StackCpumask::new_zero();
    let max = cpu::with_online_cpus(|online| {
        let mut max = 0;
        for cpu in cpu::possible_cpus() {
            if let Some(policy) = lunar::cpufreq::PolicyRef::get(cpu) {
                let freq = policy.cpuinfo_max_freq();
                if freq >= max {
                    max = freq;
                    policy.copy_related_cpus(&mut fastest);
                }
            }
        }
        if max != 0 {
            online.copy_mask(&mut allowed);
            for cpu in cpu::possible_cpus() {
                let cpu = CpuId::from_u32(cpu).expect("possible CPU is in range");
                if fastest.test(cpu) {
                    allowed.clear(cpu);
                }
            }
        }
        max
    });
    max != 0 && !allowed.empty() && cpu::set_current_affinity(&allowed).is_ok()
}

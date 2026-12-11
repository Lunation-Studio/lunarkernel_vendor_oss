// SPDX-License-Identifier: GPL-2.0-only

//! Lock, C state samples, tracepoints and C entry points for cluster core control.
#![allow(unsafe_code)]

use core::{
    cell::UnsafeCell,
    mem::{
        offset_of,
        size_of,
        MaybeUninit, //
    },
    ops::{
        Deref,
        DerefMut, //
    },
    ptr::{
        addr_of,
        addr_of_mut, //
                     //
    },
    sync::atomic::{
        AtomicPtr,
        AtomicU32,
        AtomicU64,
        Ordering::{
            Acquire,
            Relaxed,
            Release, //
        }, //
    }, //
};

use lunar::raw::Opaque;

use lunar::{
    bindings as b,
    c_owned::SpinLock,
    cpu::PossibleCpu,
    kthread::{
        Context,
        KThread,
        ThreadFn, //
    },
    prelude::*,
    sync::{
        read_once,
        IrqSaveSpinGuard, //
    }, //
};

pub(crate) use sysfs::attach as attach_sysfs;

pub(crate) use sysfs::{
    mask_scratch,
    parse_list,
    parse_mask,
    parse_value, //
};

use super::generated as c;

use crate::core_ctl::{
    self,
    ClusterReady,
    Mask,
    State, //
};

mod sysfs;

pub(crate) const CLUSTERS: usize = c::MAX_CLUSTERS as usize;
pub(crate) const CPUS: usize = c::WALT_NR_CPUS as usize;
pub(crate) const CLUSTER_CPUS: usize = c::MAX_CPUS_PER_CLUSTER as usize;

const _: () = {
    assert!(size_of::<b::cpumask>() == size_of::<Mask>());
    assert!(offset_of!(b::cpumask, bits) == 0);
    assert!(size_of::<c::sched_avg_stats>() == 5 * size_of::<i32>());
};

pub(crate) struct ClusterCount(AtomicU32);

impl ClusterCount {
    pub(crate) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    pub(crate) fn publish(&self, count: usize) {
        self.0.store(count.min(CLUSTERS) as u32, Release);
    }

    #[inline(always)]
    pub(crate) fn get(&self) -> usize {
        self.0.load(Acquire) as usize
    }

    #[inline(always)]
    pub(crate) fn prefix<'a, T>(&self, slots: &'a [T; CLUSTERS]) -> &'a [T] {
        let count = self.0.load(Relaxed) as usize;
        // SAFETY: The count starts at zero and publish() never stores more than CLUSTERS.
        // All slots are initialized even before they are configured by core_ctl_init.
        unsafe { core::slice::from_raw_parts(slots.as_ptr(), count) }
    }

    #[inline(always)]
    pub(crate) fn slot<'a, T>(&self, slots: &'a [T; CLUSTERS], index: usize) -> Option<&'a T> {
        (index < self.get()).then(|| {
            // SAFETY: The published count is bounded by CLUSTERS.
            unsafe { slots.get_unchecked(index) }
        })
    }
}

struct Global {
    lock: Opaque<b::spinlock_t>,
    state: UnsafeCell<State>,
}

// SAFETY: The state is accessed only while holding the associated kernel spinlock.
unsafe impl Sync for Global {}

pub(crate) struct StateGuard {
    _lock: IrqSaveSpinGuard<b::raw_spinlock_t>,
}

impl Deref for StateGuard {
    type Target = State;

    #[inline(always)]
    fn deref(&self) -> &State {
        // SAFETY: The guard holds the exclusive state lock; the borrow ends before unlock.
        unsafe { &*GLOBAL.state.get() }
    }
}

impl DerefMut for StateGuard {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut State {
        // SAFETY: The unique guard holds the exclusive state lock.
        unsafe { &mut *GLOBAL.state.get() }
    }
}

pub(crate) struct StateIrqGuard(core::marker::PhantomData<*mut ()>);

impl Deref for StateIrqGuard {
    type Target = State;

    fn deref(&self) -> &State {
        // SAFETY: The guard holds the same lock as all writers.
        unsafe { &*GLOBAL.state.get() }
    }
}

impl Drop for StateIrqGuard {
    fn drop(&mut self) {
        // SAFETY: The guard stays on the acquiring execution context and owns the IRQ-on lock.
        unsafe { b::_raw_spin_unlock_irq(GLOBAL.lock.get().cast()) };
    }
}

struct Daemon;

impl ThreadFn for Daemon {
    fn run(&self, ctx: &Context) -> i32 {
        loop {
            // SAFETY: The registered thread body changes its own state with the C barrier.
            unsafe { b::shim_set_current_state(b::TASK_INTERRUPTIBLE) };
            // SAFETY: The pending lock is initialized before the daemon is created.
            let mut guard = unsafe { IrqSaveSpinGuard::raw(pending_lock()) };
            // SAFETY: Both writers and this reader hold the pending lock.
            if !unsafe { addr_of!(core_ctl_pending).read() } {
                drop(guard);
                // SAFETY: The daemon is in process context and has released the IRQ-save lock.
                unsafe { b::schedule() };
                if ctx.should_stop() {
                    break;
                }
                // SAFETY: The same initialized pending lock is reacquired after scheduling.
                guard = unsafe { IrqSaveSpinGuard::raw(pending_lock()) };
            }
            // SAFETY: The daemon changes its own state. The pending flag is exclusively locked.
            unsafe {
                b::shim_set_current_state(b::TASK_RUNNING);
                addr_of_mut!(core_ctl_pending).write(false);
            }
            drop(guard);
            core_ctl::run_adjustment();
        }
        0
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Metric {
    Running,
    Misfit,
    Max,
    Scaled,
    Giant,
}

#[derive(Clone, Copy)]
pub(crate) struct Stats(*const c::sched_avg_stats);

impl Stats {
    #[inline(always)]
    pub(crate) fn cpus(self, mask: Mask) -> impl Iterator<Item = (u32, CpuStats)> {
        Mask(mask.0 & ((1u64 << CPUS) - 1)).map(move |cpu| {
            // SAFETY: The mask yields indices strictly below the fixed table length.
            (cpu, CpuStats(unsafe { self.0.add(cpu as usize) }))
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CpuStats(*const c::sched_avg_stats);

impl CpuStats {
    #[inline(always)]
    pub(crate) fn read(self, metric: Metric) -> i32 {
        // SAFETY: sched_avg returns a permanent WALT_NR_CPUS table. Its poll path writes each
        // integer in the per-CPU rq sampling loop. Rollover normally serializes the snapshot.
        unsafe {
            let ptr = self.0.cast();
            let value = match metric {
                Metric::Running => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr) }>(ptr)
                }
                Metric::Misfit => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_misfit) }>(ptr)
                }
                Metric::Max => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_max) }>(ptr)
                }
                Metric::Scaled => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_scaled) }>(ptr)
                }
                Metric::Giant => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_giant) }>(ptr)
                }
            };
            value as i32
        }
    }
}

static GLOBAL: Global = Global {
    lock: Opaque::uninit(),
    state: UnsafeCell::new(State::EMPTY),
};

#[no_mangle]
static mut core_ctl_pending_lock: MaybeUninit<b::spinlock_t> = MaybeUninit::zeroed();

#[no_mangle]
static mut core_ctl_pending: bool = false;

#[no_mangle]
static core_ctl_thread: AtomicPtr<b::task_struct> = AtomicPtr::new(core::ptr::null_mut());

static DAEMON: Daemon = Daemon;

#[no_mangle]
static cpus_paused_by_us: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static cpus_part_paused_by_us: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static mut cpus_for_sbt_pause: b::cpumask = b::cpumask { bits: [0] };

#[no_mangle]
static part_haltable_cpus: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static now_is_sbt: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[no_mangle]
static prev_is_sbt: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

lunar::atomic_notifier_head!(core_ctl_notifier: c::core_ctl_notif_data);

fn pending_lock() -> *mut b::raw_spinlock_t {
    addr_of_mut!(core_ctl_pending_lock).cast()
}

#[inline(always)]
pub(crate) fn lock() -> StateGuard {
    // SAFETY: The one-shot init ran before a cluster, callback or sysfs file was published.
    // No holder recurses or sleeps. Halt and rq policy operations keep the original lock order.
    let guard = unsafe { IrqSaveSpinGuard::raw(GLOBAL.lock.get().cast()) };
    StateGuard { _lock: guard }
}

pub(crate) fn lock_irq() -> StateIrqGuard {
    // SAFETY: Only the process-context global_state show callback takes this IRQ-on lock.
    unsafe { b::_raw_spin_lock_irq(GLOBAL.lock.get().cast()) };
    StateIrqGuard(core::marker::PhantomData)
}

pub(crate) fn init_thread() -> Result {
    // SAFETY: The one-shot WALT initializer exclusively initializes both permanent locks.
    unsafe {
        SpinLock::from_raw(GLOBAL.lock.get()).init(c"lock", lunar::sync::static_lock_class!());
        SpinLock::from_raw(pending_lock().cast()).init(c"lock", lunar::sync::static_lock_class!());
    }
    let _ = poll_stats();
    let thread = KThread::new_static(c"core_ctl", &DAEMON)?;
    core_ctl_thread.store(thread.as_ptr(), Release);
    let _ = thread.set_fifo(c::WALT_CORE_CTL_PRIORITY as i32);
    core::mem::forget(thread);
    Ok(())
}

#[inline(always)]
pub(crate) fn wake_thread(_ready: ClusterReady) {
    // SAFETY: ClusterReady acquires publication after initialization of the pending lock.
    let guard = unsafe { IrqSaveSpinGuard::raw(pending_lock()) };
    // SAFETY: All pending flag accesses use this lock.
    unsafe { addr_of_mut!(core_ctl_pending).write(true) };
    drop(guard);
    // SAFETY: Publication also follows installation of the non-null task pointer. The daemon
    // retains that reference for WALT's lifetime.
    unsafe { b::wake_up_process(core_ctl_thread.load(Relaxed)) };
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn register_update() {
    // SAFETY: The resident callback has the prototype for this platform slot and outlives it.
    unsafe { c::walt_oem_publish_core_ctl(Some(core_ctl_update)) };
}

#[inline(always)]
pub(crate) fn has_notifier() -> bool {
    !core_ctl_notifier.is_empty()
}

#[inline(never)]
pub(crate) fn notify(nr_big: u32) {
    // SAFETY: The zeroed integer-only payload has the public C layout. The trace callback
    // borrows it synchronously and cannot retain it after it returns.
    let mut data = unsafe {
        let mut data = MaybeUninit::<c::core_ctl_notif_data>::zeroed().assume_init();
        data.nr_big = nr_big;
        c::walt_fill_ta_data(&mut data);
        trace_notifier(&mut data);
        data
    };
    // The C callers ignore the chain's result as well.
    let _ = core_ctl_notifier.call(0, &mut data);
}

pub(crate) const fn all_mask() -> Mask {
    Mask(u64::MAX >> (u64::BITS - b::CONFIG_NR_CPUS))
}

pub(crate) fn default_mask() -> Mask {
    Mask(u64::MAX.wrapping_shr(u64::BITS.wrapping_sub(cpu_limit())))
}

#[inline(always)]
pub(crate) fn mask_weight(mask: Mask) -> u32 {
    let bits = mask.0 & all_mask().0;
    if b::CONFIG_NR_CPUS <= u32::BITS {
        (bits as u32).count_ones()
    } else {
        bits.count_ones()
    }
}

/// Samples a C mask without creating a shared reference to its mutable storage.
///
/// # Safety
/// The pointer must name a live, aligned `cpumask`. Writers use native-width accesses.
#[inline(always)]
unsafe fn mask_at(mask: *const b::cpumask) -> Mask {
    // SAFETY: Each WALT cpumask is one word, and the caller supplies its writer protocol.
    Mask(unsafe { read_once::read_u64::<0>(mask.cast()) })
}

#[inline(always)]
pub(crate) fn has_cpu(mask: Mask) -> bool {
    mask.0.trailing_zeros() < cpu_limit()
}

#[inline(always)]
fn cpu_limit() -> u32 {
    // SAFETY: Boot CPU setup fixes nr_cpu_ids before WALT is initialized.
    unsafe { addr_of!(b::nr_cpu_ids).read() }
}

#[inline(always)]
pub(crate) fn possible() -> Mask {
    // SAFETY: The possible mask is permanent and fixed after boot CPU setup.
    Mask(unsafe { addr_of!(b::__cpu_possible_mask).read().bits[0] as u64 })
}

#[inline(always)]
pub(crate) fn online() -> Mask {
    // SAFETY: CPU hotplug changes bits in the permanent online mask with atomic bitops.
    unsafe { mask_at(addr_of!(b::__cpu_online_mask)) }
}

#[inline(always)]
pub(crate) fn halted() -> Mask {
    // SAFETY: halt.rs changes bits in this mask using bitops under halt_lock.
    unsafe { mask_at(super::halt::halted().as_raw()) }
}

#[inline(always)]
pub(crate) fn part_halted() -> Mask {
    // SAFETY: halt.rs changes bits in this mask using bitops under halt_lock.
    unsafe { mask_at(super::halt::partly_halted().as_raw()) }
}

pub(crate) fn is_active(cpu: u32) -> bool {
    // SAFETY: CPU hotplug changes bits in the permanent active mask with atomic bitops.
    let active = unsafe { mask_at(addr_of!(b::__cpu_active_mask)) };
    active.has(cpu) && !halted().has(cpu) && !part_halted().has(cpu)
}

#[inline(always)]
fn claim_slot(partial: bool) -> &'static AtomicU64 {
    if partial {
        &cpus_part_paused_by_us
    } else {
        &cpus_paused_by_us
    }
}

#[inline(always)]
pub(crate) fn claimed(partial: bool) -> Mask {
    Mask(claim_slot(partial).load(Relaxed))
}

pub(crate) fn record_claims(cpus: Mask, pause: bool, partial: bool) {
    // The window path and the core control thread both update the claims after their
    // halt calls return, without a common lock. A single atomic read-modify-write keeps
    // one path from writing back a stale mask over the other's bits.
    let slot = claim_slot(partial);
    if pause {
        slot.fetch_or(cpus.0, Relaxed);
    } else {
        slot.fetch_and(!cpus.0, Relaxed);
    }
}

pub(crate) fn set_haltable(cpus: Mask, enabled: bool) {
    // Writers for different clusters can run at the same time; each changes only its own
    // cluster's bits with one atomic operation.
    if enabled {
        part_haltable_cpus.fetch_or(cpus.0, Relaxed);
    } else {
        part_haltable_cpus.fetch_and(!cpus.0, Relaxed);
    }
}

#[inline(always)]
pub(crate) fn quiet() -> bool {
    // SAFETY: The power-transition and WALT initialization paths publish this C bool.
    unsafe { read_once::read_u8::<0>(addr_of!(c::walt_quiet_state).cast()) != 0 }
}

pub(crate) fn disabled() -> bool {
    // SAFETY: WALT's stop_machine initialization path clears this C bool.
    unsafe { read_once::read_u8::<0>(addr_of!(c::walt_disabled).cast()) != 0 }
}

#[inline(always)]
pub(crate) fn rotation_stop() -> u64 {
    // SAFETY: The WALT rotation update path writes this aligned timestamp as a u64 outside
    // state_lock; preserve the original unlocked sampling of rotation hysteresis.
    unsafe { read_once::read_u64::<0>(addr_of!(c::walt_rotation_stop_hyst_start_ts).cast()) }
}

#[inline(always)]
pub(crate) fn clock() -> u64 {
    // SAFETY: WALT's scheduler clock is callable from the scheduler and process contexts.
    unsafe { c::walt_sched_clock() }
}

#[inline(always)]
pub(crate) fn now_ms() -> i64 {
    // SAFETY: ktime_get is non-sleeping and needs no caller-owned storage.
    unsafe { b::ktime_get() / 1_000_000 }
}

#[inline(always)]
pub(crate) fn util_pct(cpu: u32) -> u32 {
    // SAFETY: The rollover iterator supplies initialized possible CPUs.
    unsafe { c::sched_get_cpu_util_pct(cpu as i32) }
}

#[inline(always)]
fn wrq(cpu: u32) -> *const c::walt_rq {
    // SAFETY: Callers use CPUs from the initialized topology or from configured cluster LRUs.
    unsafe { PossibleCpu::new_unchecked(cpu) }
        .offset()
        .ptr(addr_of_mut!(c::walt_rq))
}

#[inline(always)]
pub(crate) fn high_irqload(cpu: u32) -> bool {
    // SAFETY: walt.c updates high_irqload under the CPU's rq lock and enforces IRQ load
    // through its own mask lock. Core control takes neither writer lock and samples each once.
    unsafe {
        read_once::read_u8::<{ offset_of!(c::walt_rq, high_irqload) }>(wrq(cpu).cast()) != 0
            || mask_at(addr_of!(c::walt_enforce_high_irq_cpu_mask)).has(cpu)
    }
}

#[inline(always)]
pub(crate) fn sched_clusters() -> usize {
    // SAFETY: WALT publishes the cluster count with topology before core_ctl_init.
    unsafe { addr_of!(c::num_sched_clusters).read() as usize }
}

#[inline(always)]
fn ordered_mask(index: usize) -> Mask {
    // SAFETY: WALT builds cpu_array[0] and publishes the fixed topology before core_ctl_init.
    unsafe { Mask((*addr_of!(c::cpu_array).read().read().add(index)).bits[0] as u64) }
}

#[inline(always)]
pub(crate) fn non_large_mask(count: usize) -> Mask {
    let mut cpus = 0;
    for index in 0..count.saturating_sub(1).min(CLUSTERS - 1) {
        cpus |= ordered_mask(index).0;
    }
    Mask(cpus)
}

#[inline(always)]
pub(crate) fn large_busy() -> bool {
    let last = sched_clusters().wrapping_sub(1);
    if last >= CLUSTERS {
        return false;
    }
    let mask = ordered_mask(last);
    let mut cpus = mask;
    let Some(first) = cpus.next() else {
        return false;
    };
    // SAFETY: The cluster's CPUs have permanent rq storage. WALT capacity updates write
    // cpu_capacity_orig under the rq lock; SBT samples it without acquiring that lock.
    let capacity = |cpu| unsafe {
        read_once::read_word::<{ offset_of!(c::walt_rq, cpu_capacity_orig) }>(wrq(cpu).cast())
    };
    // SAFETY: WALT updates cumulative_runnable_avg_scaled under the CPU rq lock.
    let util = |cpu| unsafe {
        read_once::read_u64::<
            {
                offset_of!(c::walt_rq, walt_stats)
                    + offset_of!(c::walt_sched_stats, cumulative_runnable_avg_scaled)
            },
        >(wrq(cpu).cast())
        .min(capacity(cpu) as u64)
    };
    mask.into_iter().any(|cpu| util(cpu) > 200) && capacity(first) >= 700
}

pub(crate) fn topology() -> impl Iterator<Item = Mask> {
    // SAFETY: The one-shot core_ctl init runs after WALT publishes its cluster list, whose
    // nodes and CPU memberships remain resident. Walk in list order as in the C initializer.
    let head = addr_of!(c::cluster_head);
    // SAFETY: The initialized list sentinel and node pointers have permanent storage.
    let mut node = unsafe { (*head).next };
    core::iter::from_fn(move || {
        if core::ptr::eq(node, head) || node.is_null() {
            return None;
        }
        // SAFETY: This is a list member of a permanent walt_sched_cluster.
        unsafe {
            let cluster = node
                .cast::<u8>()
                .sub(offset_of!(c::walt_sched_cluster, list))
                .cast::<c::walt_sched_cluster>();
            node = (*node).next;
            Some(Mask((*cluster).cpus.bits[0] as u64))
        }
    })
}

pub(crate) fn cpu_device(cpu: u32) -> Option<bool> {
    // SAFETY: CPU devices with WALT topology membership stay registered through core_ctl init.
    let disabled = unsafe { c::walt_core_ctl_cpu_disabled(cpu) };
    (disabled >= 0).then_some(disabled > 0)
}

#[inline(always)]
pub(crate) fn poll_stats() -> Stats {
    static EMPTY: [c::sched_avg_stats; CPUS] = [c::sched_avg_stats {
        nr: 0,
        nr_misfit: 0,
        nr_max: 0,
        nr_scaled: 0,
        nr_giant: 0,
    }; CPUS];
    // SAFETY: sched_avg publishes its permanent result table after polling initialized CPUs.
    let stats = unsafe { c::sched_get_nr_running_avg() };
    Stats(if stats.is_null() {
        EMPTY.as_ptr()
    } else {
        stats
    })
}

#[inline(always)]
pub(crate) fn update_smart_freq(window: u64, giant: i32, big: i32, wakeups: u32) {
    // SAFETY: The window path has dropped state_lock and keeps the original lock order.
    unsafe { c::walt_rotation_checkpoint(window, giant) };
    crate::smart_freq::update_reasons(window, big, wakeups);
}

#[inline(always)]
pub(crate) fn sbt_enabled() -> bool {
    // SAFETY: The proc_douintvec_minmax handler writes this u32 with WRITE_ONCE.
    unsafe { read_once::read_u32::<0>(addr_of!(c::sysctl_sched_sbt_enable).cast()) != 0 }
}

#[inline(always)]
pub(crate) fn sbt_delay() -> i32 {
    // SAFETY: The proc_douintvec handler writes this u32; the SBT counter is an int.
    unsafe { read_once::read_u32::<0>(addr_of!(c::sysctl_sched_sbt_delay_windows).cast()) as i32 }
}

#[inline(always)]
pub(crate) fn sbt_mask() -> Mask {
    // SAFETY: walt_proc_sbt_pause_handler copies the permanent mask under SBT_PAUSE_LOCK.
    // The rollover reader does not take that mutex and tolerates either complete word.
    unsafe { mask_at(addr_of!(cpus_for_sbt_pause)) }
}

#[inline(always)]
pub(crate) fn sbt_flag(current: bool) -> bool {
    if current {
        now_is_sbt.load(Relaxed)
    } else {
        prev_is_sbt.load(Relaxed)
    }
}

#[inline(always)]
pub(crate) fn set_sbt_flag(current: bool, value: bool) {
    if current {
        now_is_sbt.store(value, Relaxed)
    } else {
        prev_is_sbt.store(value, Relaxed)
    }
}

#[inline(always)]
pub(crate) fn halt_sbt(mask: &mut Mask, pause: bool) {
    let mut cpus = b::cpumask {
        bits: [mask.0 as _],
    };
    // SAFETY: The mutable mask lives through the synchronous halt API, without state_lock.
    unsafe {
        if pause {
            c::walt_pause_cpus(&mut cpus, c::pause_client_PAUSE_SBT);
        } else {
            c::walt_resume_cpus(&mut cpus, c::pause_client_PAUSE_SBT);
        }
    }
    *mask = Mask(cpus.bits[0] as u64);
}

pub(crate) fn halt_core_ctl(mask: &mut Mask, pause: bool, partial: bool) -> i32 {
    let mut cpus = b::cpumask {
        bits: [mask.0 as _],
    };
    let client = c::pause_client_PAUSE_CORE_CTL;
    // SAFETY: walt_halt borrows and may narrow the local mask, and takes its own locks after
    // state_lock was dropped in the selection pass.
    let ret = unsafe {
        match (pause, partial) {
            (true, true) => c::walt_partial_pause_cpus(&mut cpus, client),
            (true, false) => c::walt_pause_cpus(&mut cpus, client),
            (false, true) => c::walt_partial_resume_cpus(&mut cpus, client),
            (false, false) => c::walt_resume_cpus(&mut cpus, client),
        }
    };
    *mask = Mask(cpus.bits[0] as u64);
    ret
}

pub(crate) fn log_group(cpu: u32) {
    // SAFETY: This fixed format takes an int.
    unsafe {
        b::_printk(
            c"\x016core_ctl: Creating CPU group %d\n".as_ptr().cast(),
            cpu as i32,
        )
    };
}

pub(crate) fn log_cluster_limit() {
    // SAFETY: This fixed format takes an unsigned int.
    unsafe {
        b::_printk(
            c"\x013core_ctl: Unsupported number of clusters. Only %u supported\n"
                .as_ptr()
                .cast(),
            CLUSTERS as u32,
        )
    };
}

pub(crate) fn log_cpu_limit() {
    // SAFETY: This fixed format takes no arguments.
    unsafe {
        b::_printk(
            c"\x013core_ctl: HW configuration not supported\n"
                .as_ptr()
                .cast(),
        )
    };
}

pub(crate) fn log_cpu_init(cpu: u32) {
    // SAFETY: This fixed format takes an unsigned int.
    unsafe { b::_printk(c"\x016core_ctl: Init CPU%u state\n".as_ptr().cast(), cpu) };
}

pub(crate) fn log_group_error(error: i32) {
    // SAFETY: This fixed format takes an int.
    unsafe {
        b::_printk(
            c"\x014core_ctl: unable to create core ctl group: %d\n"
                .as_ptr()
                .cast(),
            error,
        )
    };
}

#[inline(always)]
pub(crate) fn log_select(cpu: u32, pause: bool) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: This call passes only scalar arguments to the original pr_debug formats.
    unsafe {
        c::walt_core_ctl_debug_select(cpu, pause)
    };
    let _ = (cpu, pause);
}

#[inline(always)]
pub(crate) fn log_adjust(cpu: u32, active: u32, need: u32) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: This call passes only scalar arguments to the original pr_debug format.
    unsafe {
        c::walt_core_ctl_debug_adjust(cpu, active, need)
    };
    let _ = (cpu, active, need);
}

#[inline(always)]
pub(crate) fn log_halt_error(cpus: Mask, claims: Mask, pause: bool, partial: bool) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: The logger formats the two local masks synchronously.
    unsafe {
        let cpus = b::cpumask {
            bits: [cpus.0 as _],
        };
        let claims = b::cpumask {
            bits: [claims.0 as _],
        };
        c::walt_core_ctl_debug_halt(&cpus, &claims, pause, partial);
    }
    let _ = (cpus, claims, pause, partial);
}

#[inline(always)]
pub(crate) fn trace_eval(
    cpu: u32,
    last: u32,
    need: u32,
    active: u32,
    now: bool,
    possible: bool,
    timestamp: i64,
) {
    // SAFETY: The trace function copies these scalars synchronously under state_lock.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_core_ctl_eval_need(
            cpu,
            last,
            need,
            active,
            u32::from(now),
            u32::from(possible),
            u32::from(now && possible),
            timestamp,
        )
    });
}

#[inline(always)]
pub(crate) fn trace_need(
    cpu: i32,
    need: i32,
    misfit: i32,
    nrrun: i32,
    min_misfit: u32,
    max: i32,
    strict: i32,
    assist: i32,
    misfit_assist: i32,
    nr_assist: i32,
    busy: i32,
    min_assist: u32,
) {
    // SAFETY: The original tracepoint consumes the scalar window samples synchronously.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_core_ctl_update_nr_need(
            cpu,
            need,
            misfit,
            nrrun,
            min_misfit,
            max,
            strict,
            assist,
            misfit_assist,
            nr_assist,
            busy,
            min_assist,
        )
    });
}

#[inline(always)]
pub(crate) fn trace_notifier(data: &mut c::core_ctl_notif_data) {
    // SAFETY: The tracepoint borrows the arrays for this call only, before the notifier chain.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_core_ctl_notif_data(
            data.nr_big,
            data.coloc_load_pct,
            data.ta_util_pct.as_mut_ptr(),
            data.cur_cap_pct.as_mut_ptr(),
        )
    });
}

#[inline(always)]
pub(crate) fn trace_boost(count: u32, result: i32) {
    // SAFETY: The original tracepoint consumes these scalars synchronously.
    lunar::c_trace!(unsafe { c::rust_do_trace_core_ctl_set_boost(count, result) });
}

#[inline(always)]
pub(crate) fn trace_sbt(previous: bool, now: bool, windows: i32, prime: i32) {
    // SAFETY: The tracepoint gets the same permanent C mask as before and copies its value.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_core_ctl_sbt(
            addr_of_mut!(c::cpus_for_sbt_pause),
            previous,
            now,
            windows,
            prime,
        )
    });
}

/// Registers a C-owned notifier block.
///
/// # Safety
/// The C caller retains a valid block and callback until synchronous unregistration. The
/// callback reads the data as a `struct core_ctl_notif_data` that it borrows only until it
/// returns and does not keep the address of.
#[lunar::export(c_header)]
unsafe fn core_ctl_notifier_register(block: *mut b::notifier_block) {
    // SAFETY: The caller owns the callback's lifetime until it unregisters the block, and the
    // callback borrows the data only for the call, as the chain requires.
    let _ = unsafe { core_ctl_notifier.register_raw(block) };
}

/// Unregisters a previously registered C-owned block.
///
/// # Safety
/// The caller must provide the live block and a context that may wait for RCU readers.
#[lunar::export(c_header)]
unsafe fn core_ctl_notifier_unregister(block: *mut b::notifier_block) {
    // SAFETY: The caller keeps the block live until this call drains the chain's readers.
    let _ = unsafe { core_ctl_notifier.unregister_raw(block) };
}

// SAFETY: This symbol has a single definition and matches the C declaration.
#[no_mangle]
pub(crate) extern "C" fn walt_core_ctl_set_busy(flag: u32, value: u32) {
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    core_ctl::set_busy(flag, value);
    #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
    let _ = (flag, value);
}

#[no_mangle]
pub(crate) extern "C" fn core_ctl_set_cluster_boost(index: i32, boost: bool) -> i32 {
    core_ctl::set_cluster_boost(index, boost)
}

#[no_mangle]
pub(crate) extern "C" fn core_ctl_update() {
    core_ctl::update();
}

#[no_mangle]
#[inline(never)]
pub(crate) extern "C" fn sbt_ctl_check(wakeups: u32) {
    core_ctl::sbt_check(wakeups);
}

#[no_mangle]
pub(crate) extern "C" fn core_ctl_check(window: u64, wakeups: u32) {
    core_ctl::check(window, wakeups);
}

/// Initializes core control after WALT topology and per-CPU state are ready.
///
/// # Safety
/// Only the one-shot WALT initializer may call this. Its thread and files are resident.
#[no_mangle]
pub(crate) unsafe extern "C" fn core_ctl_init() -> i32 {
    core_ctl::init().map_or_else(|error| error.to_errno(), |()| 0)
}

// SPDX-License-Identifier: GPL-2.0-only

//! Lock and C entry points for cluster core control.
#![allow(unsafe_code)]

mod env;
mod sysfs;
mod trace;

pub(crate) use env::*;
pub(crate) use sysfs::attach as attach_sysfs;
pub(crate) use sysfs::{
    mask_scratch,
    parse_list,
    parse_mask,
    parse_value, //
};
pub(crate) use trace::*;

use super::generated as c;
use crate::core_ctl::{
    self,
    ClusterReady,
    State, //
};
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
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
        Ordering::{
            Acquire,
            Relaxed,
            Release, //
        }, //
    }, //
};
use kernel::types::Opaque;
use lunar::{
    bindings as b,
    kthread::{
        Context,
        KThread,
        ThreadFn, //
    },
    prelude::*,
    sync::IrqSaveSpinGuard, //
};

pub(crate) const CLUSTERS: usize = c::MAX_CLUSTERS as usize;
pub(crate) const CPUS: usize = c::WALT_NR_CPUS as usize;
pub(crate) const CLUSTER_CPUS: usize = c::MAX_CPUS_PER_CLUSTER as usize;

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

fn pending_lock() -> *mut b::raw_spinlock_t {
    addr_of_mut!(core_ctl_pending_lock).cast()
}

pub(crate) struct StateGuard {
    _lock: IrqSaveSpinGuard<b::raw_spinlock_t>,
}

#[inline(always)]
pub(crate) fn lock() -> StateGuard {
    // SAFETY: The one-shot init ran before a cluster, callback or sysfs file was published.
    // No holder recurses or sleeps. Halt and rq policy operations keep the original lock order.
    let guard = unsafe { IrqSaveSpinGuard::raw(GLOBAL.lock.get().cast()) };
    StateGuard { _lock: guard }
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

pub(crate) fn lock_irq() -> StateIrqGuard {
    // SAFETY: Only the process-context global_state show callback takes this IRQ-on lock.
    unsafe { b::_raw_spin_lock_irq(GLOBAL.lock.get().cast()) };
    StateIrqGuard(core::marker::PhantomData)
}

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

static DAEMON: Daemon = Daemon;

impl ThreadFn for Daemon {
    fn run(&self, ctx: &Context) -> i32 {
        loop {
            // SAFETY: The registered thread body changes its own state with the C barrier.
            unsafe { c::walt_core_ctl_task_state(b::TASK_INTERRUPTIBLE as _) };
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
                c::walt_core_ctl_task_state(b::TASK_RUNNING as _);
                addr_of_mut!(core_ctl_pending).write(false);
            }
            drop(guard);
            core_ctl::run_adjustment();
        }
        0
    }
}

pub(crate) fn init_thread() -> Result {
    // SAFETY: The one-shot WALT initializer exclusively initializes both permanent locks.
    unsafe {
        c::walt_core_ctl_spin_init(GLOBAL.lock.get());
        c::walt_core_ctl_pending_init(pending_lock().cast());
    }
    let _ = env::poll_stats();
    let thread = KThread::new_static_cstr(c"core_ctl", &DAEMON)?;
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

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn register_update() {
    // SAFETY: The resident callback has the prototype for this platform slot and outlives it.
    unsafe { c::walt_oem_publish_core_ctl(Some(core_ctl_update)) };
}

#[inline(always)]
pub(crate) fn has_notifier() -> bool {
    // SAFETY: These are the matched kernel preemptible RCU read-side operations. Notifier
    // register/unregister change head under the chain lock; this check never dereferences it.
    unsafe {
        #[cfg(CONFIG_PREEMPT_RCU)]
        b::__rcu_read_lock();
        let head = addr_of!((*notifier()).head);
        let present = lunar::sync::read_once::read_word::<0>(head.cast()) != 0;
        #[cfg(CONFIG_PREEMPT_RCU)]
        b::__rcu_read_unlock();
        present
    }
}

#[inline(always)]
fn notifier() -> *mut b::atomic_notifier_head {
    addr_of_mut!(c::core_ctl_notifier)
}

#[inline(never)]
pub(crate) fn notify(nr_big: u32) {
    // SAFETY: The zeroed integer-only payload has the public C layout. The notifier and trace
    // callbacks borrow it synchronously and cannot retain it after they return.
    unsafe {
        let mut data = MaybeUninit::<c::core_ctl_notif_data>::zeroed().assume_init();
        data.nr_big = nr_big;
        c::walt_fill_ta_data(&mut data);
        trace::trace_notifier(&mut data);
        b::atomic_notifier_call_chain(notifier(), 0, addr_of_mut!(data).cast());
    }
}

/// Registers a C-owned notifier block.
///
/// # Safety
/// The C caller retains a valid block and callback until synchronous unregistration.
unsafe fn notifier_register(block: *mut b::notifier_block) {
    // SAFETY: ATOMIC_NOTIFIER_HEAD initializes this permanent chain before any caller can
    // register. The caller owns the callback's lifetime.
    unsafe { b::atomic_notifier_chain_register(notifier(), block) };
}

/// Unregisters a previously registered C-owned block.
///
/// # Safety
/// The caller must provide the live block and a context that may wait for RCU readers.
unsafe fn notifier_unregister(block: *mut b::notifier_block) {
    // SAFETY: The caller keeps the block live until this call drains the chain's readers.
    unsafe { b::atomic_notifier_chain_unregister(notifier(), block) };
}

lunar::export! {
    unsafe fn core_ctl_notifier_register(block: *mut b::notifier_block) => notifier_register;
}

lunar::export! {
    unsafe fn core_ctl_notifier_unregister(block: *mut b::notifier_block) => notifier_unregister;
}

// SAFETY: This symbol has a single definition and matches the C declaration.
#[no_mangle]
pub(crate) extern "C" fn walt_core_ctl_set_busy(flag: u32, value: u32) {
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
    core_ctl::set_busy(flag, value);
    #[cfg(not(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS))]
    let _ = (flag, value);
}

lunar::export! {
    fn core_ctl_set_boost(boost: bool) -> i32 => core_ctl::set_boost;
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

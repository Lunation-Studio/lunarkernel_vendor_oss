// SPDX-License-Identifier: GPL-2.0

//! Runqueues (`struct rq`), scheduling domains and the energy model, read through views.
//!
//! A [`Rq`] is a CPU's runqueue. Without its lock, only the snapshot reads that C also does
//! without the lock are offered. [`RqLocked`] is the same runqueue while the borrow proves that
//! its lock is held: a lock guard hands it out, and so do the hook table entries whose C caller
//! holds the lock.
//!
//! | lunar | C |
//! |---|---|
//! | `Rq::of(cpu)` | `cpu_rq(cpu)` |
//! | `rq.nr_running()` | `READ_ONCE(rq->nr_running)` |
//! | `rq.curr(&rcu)` | `rcu_dereference(rq->curr)` |
//! | `let locked = rq.lock();` / drop | `rq_lock_irqsave(rq, &rf);` / `rq_unlock_irqrestore()` |
//! | `Rq::double_lock(a, b)` / drop | `local_irq_save(); double_rq_lock(a, b);` / unlock, restore |
//! | `task.rq_lock()` / drop | `rq = task_rq_lock(p, &rf);` / `task_rq_unlock(rq, p, &rf)` |
//! | `locked.update_clock(); locked.clock()` | `update_rq_clock(rq); rq_clock(rq)` |
//! | `for p in locked.cfs_tasks()` | `list_for_each_entry(p, &rq->cfs_tasks, se.group_node)` |
//!
//! The guards keep interrupts disabled and the runqueue lock held, so each also proves "this
//! CPU" ([`cpu::Pinned`](crate::cpu::Pinned)); none can leave the task that took it. As in C,
//! taking a runqueue lock that the task already holds, or a second one other than through
//! [`Rq::double_lock`], deadlocks: lockdep reports it in a debug build (each guard asserts that
//! the lock it takes is not held yet), and the types do not prevent it.
//!
//! Under a guard, as under an [`RqLocked`] that a hook lends, do not sleep, print with `pr_*!`
//! or wake a task: printk can wake the console waiter, and a wakeup takes runqueue locks.
//! Collect what to print and print it after the guard drops. Drop nested guards in reverse
//! order: each restores the interrupt state it saved, so dropping an outer IRQ-saving guard
//! first enables interrupts while this lock is held.

use crate::{
    bindings,
    cpu::PossibleCpu,
    sync::{
        rcu,
        read_once, //
    },
    task::Task, //
};
use core::{
    marker::PhantomData,
    ops::Deref,
    ptr::NonNull, //
};
use kernel::types::Opaque;

#[path = "sched/domain.rs"]
mod domain;
#[path = "list.rs"]
mod list;

// Offsets and sizes of the runqueue fields that are read, from Clang (bindgen/sched.h).
const NR_RUNNING: usize = bindings::lunar_rq_layout_LUNAR_RQ_NR_RUNNING as usize;
const CFS_H_NR_QUEUED: usize = bindings::lunar_rq_layout_LUNAR_RQ_CFS_H_NR_QUEUED as usize;
const RT_NR_RUNNING: usize = bindings::lunar_rq_layout_LUNAR_RQ_RT_NR_RUNNING as usize;
const CURR: usize = bindings::lunar_rq_layout_LUNAR_RQ_CURR as usize;
const CPU_CAPACITY: usize = bindings::lunar_rq_layout_LUNAR_RQ_CPU_CAPACITY as usize;
const CPU: usize = bindings::lunar_rq_layout_LUNAR_RQ_CPU as usize;
const CFS_TASKS: usize = bindings::lunar_rq_layout_LUNAR_RQ_CFS_TASKS as usize;

// The type that each getter reads has the size of the C field.
const _: () = {
    use core::mem::size_of;

    assert!(bindings::lunar_rq_layout_LUNAR_RQ_NR_RUNNING_SIZE as usize == size_of::<u32>());
    assert!(bindings::lunar_rq_layout_LUNAR_RQ_CFS_H_NR_QUEUED_SIZE as usize == size_of::<u32>());
    assert!(bindings::lunar_rq_layout_LUNAR_RQ_RT_NR_RUNNING_SIZE as usize == size_of::<u32>());
    assert!(bindings::lunar_rq_layout_LUNAR_RQ_CURR_SIZE as usize == size_of::<usize>());
    assert!(bindings::lunar_rq_layout_LUNAR_RQ_CPU_CAPACITY_SIZE as usize == size_of::<usize>());
    assert!(bindings::lunar_rq_layout_LUNAR_RQ_CPU_SIZE as usize == size_of::<u32>());
    assert!(
        bindings::lunar_rq_layout_LUNAR_RQ_CFS_TASKS_SIZE as usize
            == size_of::<bindings::list_head>()
    );
};

/// The `task_rq_lock()` and `rq_lock_irqsave()` state that the C helpers keep in the caller's
/// storage: the runqueue and its `struct rq_flags` (csrc/sched.c asserts that they fit).
type LockStorage = [crate::ffi::c_ulong; 4];

pub use domain::{
    domains,
    Domain,
    DomainFlags,
    RootDomain, //
};

/// A CPU's runqueue (`struct rq`).
///
/// Runqueues are per-CPU kernel data that live as long as the kernel.
#[repr(transparent)]
pub struct Rq(Opaque<bindings::rq>);

impl Rq {
    /// The runqueue behind a C `struct rq` pointer, for a feature's `ffi/` code.
    ///
    /// # Safety
    /// `ptr` is a runqueue that `cpu_rq()` returns.
    #[inline]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::rq) -> &'a Self {
        // SAFETY: the caller passes a live runqueue; `Rq` is a transparent wrapper of it.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The C `struct rq` pointer.
    #[inline]
    pub fn as_ptr(&self) -> *mut bindings::rq {
        self.0.get()
    }
}

/// A runqueue whose lock (`rq->__lock`) is held for the borrow.
#[repr(transparent)]
pub struct RqLocked(Rq);

impl RqLocked {
    /// The locked runqueue behind a C `struct rq` pointer, for a feature's `ffi/` code that is
    /// called with the lock held.
    ///
    /// # Safety
    /// `ptr` is a runqueue that `cpu_rq()` returns, and the caller holds its lock for `'a`.
    #[inline]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::rq) -> &'a Self {
        // SAFETY: the caller holds the lock of this live runqueue for 'a; `RqLocked` is a
        // transparent wrapper of `Rq`.
        unsafe { &*ptr.cast::<Self>() }
    }
}

impl Deref for RqLocked {
    type Target = Rq;

    #[inline]
    fn deref(&self) -> &Rq {
        &self.0
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Rq {
    /// The runqueue of `cpu` (C `cpu_rq(cpu)`).
    ///
    /// ```ignore
    /// // C: rq = cpu_rq(cpu); nr = READ_ONCE(rq->nr_running);
    /// let nr = Rq::of(cpu).nr_running();
    /// ```
    #[inline]
    pub fn of(cpu: PossibleCpu) -> &'static Rq {
        // SAFETY: a possible CPU's runqueue is per-CPU kernel data that is never freed.
        unsafe { Self::from_raw(bindings::sched_rq(cpu.id() as crate::ffi::c_int)) }
    }

    #[inline(always)]
    fn base(&self) -> *const u8 {
        self.as_ptr().cast_const().cast()
    }

    /// The runqueue's CPU (C `cpu_of(rq)`), which never changes.
    #[inline]
    pub fn cpu(&self) -> u32 {
        // SAFETY: the runqueue is live, and Clang located this int (asserted above).
        unsafe { read_once::read_u32::<CPU>(self.base()) }
    }

    /// The number of runnable tasks of all classes, a snapshot (`READ_ONCE(rq->nr_running)`).
    #[inline]
    pub fn nr_running(&self) -> u32 {
        // SAFETY: the runqueue is live, and Clang located this unsigned int (asserted above).
        unsafe { read_once::read_u32::<NR_RUNNING>(self.base()) }
    }

    /// The number of fair-class tasks queued in the whole group hierarchy, a snapshot
    /// (`READ_ONCE(rq->cfs.h_nr_queued)`, called `h_nr_running` before 6.14).
    #[inline]
    pub fn cfs_nr_running(&self) -> u32 {
        // SAFETY: the runqueue is live, and Clang located this unsigned int (asserted above).
        unsafe { read_once::read_u32::<CFS_H_NR_QUEUED>(self.base()) }
    }

    /// The number of runnable realtime tasks, a snapshot (`READ_ONCE(rq->rt.rt_nr_running)`).
    #[inline]
    pub fn rt_nr_running(&self) -> u32 {
        // SAFETY: the runqueue is live, and Clang located this unsigned int (asserted above).
        unsafe { read_once::read_u32::<RT_NR_RUNNING>(self.base()) }
    }

    /// The capacity left for fair-class tasks, a snapshot (`READ_ONCE(rq->cpu_capacity)`, what
    /// `capacity_of(cpu)` returns).
    #[inline]
    pub fn capacity(&self) -> usize {
        // SAFETY: the runqueue is live, and Clang located this unsigned long (asserted above).
        unsafe { read_once::read_word::<CPU_CAPACITY>(self.base()) }
    }

    /// The task that runs on the CPU now, a snapshot (`rcu_dereference(rq->curr)`).
    ///
    /// The RCU read lock that `rcu` proves keeps the task allocated; it may stop running or
    /// exit meanwhile (see [`Task`]). Under the runqueue lock, [`RqLocked::curr`] needs no RCU.
    ///
    /// ```ignore
    /// // C: rcu_read_lock(); pid = rcu_dereference(cpu_rq(cpu)->curr)->pid; rcu_read_unlock();
    /// let rcu = rcu::read_lock();
    /// let pid = Rq::of(cpu).curr(&rcu).pid();
    /// ```
    #[inline]
    pub fn curr<'a>(&'a self, _rcu: &'a rcu::Guard) -> &'a Task {
        // SAFETY: a task_struct is freed only after an RCU grace period once it can no longer
        // be any runqueue's curr, so it stays allocated for the read lock that _rcu proves.
        unsafe { self.curr_task() }
    }

    /// The C `rq->curr` pointer, read with `READ_ONCE`, for a feature's `ffi/` code that
    /// compares it or passes it to C; NULL before the CPU's idle task was set up.
    #[inline]
    pub fn curr_ptr(&self) -> *mut bindings::task_struct {
        // SAFETY: the runqueue is live, and Clang located this pointer (asserted above).
        unsafe { read_once::read_word::<CURR>(self.base()) as *mut bindings::task_struct }
    }

    /// # Safety
    /// The caller keeps the task that it reads allocated for `'a` (RCU or the runqueue lock).
    #[inline]
    unsafe fn curr_task<'a>(&self) -> &'a Task {
        match NonNull::new(self.curr_ptr()) {
            // SAFETY: the caller keeps the task allocated for 'a.
            Some(task) => unsafe { Task::from_raw(task.as_ptr()) },
            None => no_curr(),
        }
    }

    /// Locks the runqueue with interrupts saved and disabled (C `rq_lock_irqsave()`); dropping
    /// the guard unlocks it and restores them (`rq_unlock_irqrestore()`).
    ///
    /// The guard dereferences to [`RqLocked`]. The task must not hold this lock already, nor
    /// another runqueue lock (use [`Rq::double_lock`] for two). Do not sleep, print or wake a
    /// task while it lives (see the [module](self) notes).
    ///
    /// ```ignore
    /// // C: rq_lock_irqsave(rq, &rf); update_rq_clock(rq); now = rq_clock(rq);
    /// //    rq_unlock_irqrestore(rq, &rf);
    /// let rq = Rq::of(cpu).lock();
    /// rq.update_clock();
    /// let now = rq.clock();
    /// ```
    #[inline]
    pub fn lock(&self) -> RqGuard<'_> {
        let mut storage = LockStorage::default();
        // SAFETY: the runqueue is live; the helper asserts that the lock is not held yet and
        // keeps its rq_flags in the storage, which the guard passes back to unlock.
        unsafe { bindings::sched_rq_lock(self.as_ptr(), storage.as_mut_ptr()) };
        RqGuard {
            // SAFETY: the lock is held until the guard drops.
            rq: unsafe { RqLocked::from_raw(self.as_ptr()) },
            storage,
            _not_send: PhantomData,
        }
    }

    /// Locks two runqueues in the scheduler's order with interrupts saved and disabled (C
    /// `local_irq_save(flags); double_rq_lock(a, b);`); dropping the guard unlocks both and
    /// restores interrupts. `a` and `b` may be the same runqueue, which is locked once, as in C.
    ///
    /// ```ignore
    /// // C: local_irq_save(flags); double_rq_lock(src, dst); ...;
    /// //    double_rq_unlock(src, dst); local_irq_restore(flags);
    /// let locked = Rq::double_lock(src, dst);
    /// let (src, dst) = locked.rqs();
    /// ```
    #[inline]
    pub fn double_lock<'a>(a: &'a Rq, b: &'a Rq) -> DoubleRqGuard<'a> {
        // SAFETY: both runqueues are live; the helper asserts that neither lock is held yet,
        // disables interrupts and returns their saved state for the unlock.
        let flags = unsafe { bindings::sched_double_rq_lock(a.as_ptr(), b.as_ptr()) };
        DoubleRqGuard {
            // SAFETY: both locks are held until the guard drops.
            a: unsafe { RqLocked::from_raw(a.as_ptr()) },
            // SAFETY: as for a; the same runqueue twice is locked once.
            b: unsafe { RqLocked::from_raw(b.as_ptr()) },
            flags,
            _not_send: PhantomData,
        }
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl RqLocked {
    /// The runqueue clock in nanoseconds as of its last update (C `rq_clock(rq)`).
    ///
    /// Like C, it warns in a debug build when the clock was not updated since the lock was
    /// taken: call [`update_clock`](Self::update_clock) first.
    #[inline]
    pub fn clock(&self) -> u64 {
        // SAFETY: the borrow proves the lock that rq_clock() asserts.
        unsafe { bindings::sched_rq_clock(self.as_ptr()) }
    }

    /// The task clock in nanoseconds (C `rq_clock_task(rq)`): the runqueue clock without the
    /// time spent in interrupts and stolen by the hypervisor. Update it first, as
    /// [`clock`](Self::clock).
    #[inline]
    pub fn clock_task(&self) -> u64 {
        // SAFETY: the borrow proves the lock that rq_clock_task() asserts.
        unsafe { bindings::sched_rq_clock_task(self.as_ptr()) }
    }

    /// Updates the runqueue clocks from the CPU's scheduler clock (C `update_rq_clock(rq)`).
    #[inline]
    pub fn update_clock(&self) {
        // SAFETY: the borrow proves the lock that update_rq_clock() requires.
        unsafe { bindings::sched_update_rq_clock(self.as_ptr()) }
    }

    /// The task that runs on the CPU (C `rq->curr`); it cannot change while the lock is held.
    #[inline]
    pub fn curr(&self) -> &Task {
        // SAFETY: curr changes only under the lock that the borrow proves, and a running task
        // is not freed before it was switched out.
        unsafe { self.curr_task() }
    }

    /// The fair-class tasks queued on the runqueue (C `list_for_each_entry(p, &rq->cfs_tasks,
    /// se.group_node)`); `.rev()` walks back to front (`list_for_each_entry_reverse`).
    ///
    /// ```ignore
    /// let rq = Rq::of(cpu).lock();
    /// // C: list_for_each_entry(p, &rq->cfs_tasks, se.group_node) if (p->nr_cpus_allowed > 1) n++;
    /// let movable = rq.cfs_tasks().filter(|p| p.nr_cpus_allowed() > 1).count();
    /// ```
    #[inline]
    pub fn cfs_tasks(&self) -> impl DoubleEndedIterator<Item = &Task> {
        let offset = core::mem::offset_of!(bindings::task_struct, se.group_node);
        // SAFETY: Clang located the list head (asserted above). Its nodes are the
        // se.group_node links of queued tasks, which change and leave only under the lock that
        // the borrow proves; a queued task is not freed.
        unsafe { list::Iter::new(self.base().add(CFS_TASKS).cast(), offset) }
    }
}

#[cold]
#[inline(never)]
fn no_curr() -> ! {
    panic!("rq->curr read before the CPU's idle task was set up")
}

/// A runqueue lock held by [`Rq::lock`]; dereferences to the [`RqLocked`] runqueue.
#[must_use = "dropping the guard releases the lock at once"]
pub struct RqGuard<'a> {
    rq: &'a RqLocked,
    storage: LockStorage,
    _not_send: PhantomData<*mut ()>,
}

impl Deref for RqGuard<'_> {
    type Target = RqLocked;

    #[inline]
    fn deref(&self) -> &RqLocked {
        self.rq
    }
}

impl Drop for RqGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the storage holds the state of the lock that this guard took on this task.
        unsafe { bindings::sched_rq_unlock(self.storage.as_mut_ptr()) };
    }
}

impl crate::cpu::pinned::Sealed for RqGuard<'_> {}

/// A held runqueue lock keeps preemption disabled.
impl crate::cpu::Pinned for RqGuard<'_> {}

/// Two runqueue locks held by [`Rq::double_lock`].
#[must_use = "dropping the guard releases the locks at once"]
pub struct DoubleRqGuard<'a> {
    a: &'a RqLocked,
    b: &'a RqLocked,
    flags: crate::ffi::c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl DoubleRqGuard<'_> {
    /// The two runqueues, in the order that [`Rq::double_lock`] took them as arguments.
    #[inline]
    pub fn rqs(&self) -> (&RqLocked, &RqLocked) {
        (self.a, self.b)
    }
}

impl Drop for DoubleRqGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: this guard holds both locks on this task, with the interrupt state saved
        // before they were taken.
        unsafe { bindings::sched_double_rq_unlock(self.a.as_ptr(), self.b.as_ptr(), self.flags) };
    }
}

impl crate::cpu::pinned::Sealed for DoubleRqGuard<'_> {}

/// Held runqueue locks keep preemption disabled.
impl crate::cpu::Pinned for DoubleRqGuard<'_> {}

/// A task's `pi_lock` and runqueue lock held by [`Task::rq_lock`]; dereferences to the
/// [`RqLocked`] runqueue that the task is on, which it cannot leave while the guard lives.
#[must_use = "dropping the guard releases the locks at once"]
pub struct TaskRqGuard<'a> {
    task: &'a Task,
    rq: &'a RqLocked,
    storage: LockStorage,
    _not_send: PhantomData<*mut ()>,
}

impl<'a> TaskRqGuard<'a> {
    #[inline]
    pub(crate) fn new(task: &'a Task) -> Self {
        let mut storage = LockStorage::default();
        // SAFETY: the borrow keeps the task allocated; the helper asserts that neither lock is
        // held yet and keeps its rq_flags in the storage, which the guard passes back.
        let rq = unsafe { bindings::sched_task_lock(task.as_ptr(), storage.as_mut_ptr()) };
        Self {
            task,
            // SAFETY: task_rq_lock() returns the task's runqueue, locked until the guard drops.
            rq: unsafe { RqLocked::from_raw(rq) },
            storage,
            _not_send: PhantomData,
        }
    }
}

impl Deref for TaskRqGuard<'_> {
    type Target = RqLocked;

    #[inline]
    fn deref(&self) -> &RqLocked {
        self.rq
    }
}

impl Drop for TaskRqGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: the storage holds the state of the locks that this guard took on this task.
        unsafe { bindings::sched_task_unlock(self.task.as_ptr(), self.storage.as_mut_ptr()) };
    }
}

impl crate::cpu::pinned::Sealed for TaskRqGuard<'_> {}

/// A held runqueue lock keeps preemption disabled.
impl crate::cpu::Pinned for TaskRqGuard<'_> {}

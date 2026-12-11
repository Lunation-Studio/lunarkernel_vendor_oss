// SPDX-License-Identifier: GPL-2.0

//! The CPU stopper: `stop_machine()`, `stop_one_cpu()` and `stop_one_cpu_nowait()`.

use super::PossibleCpu;
use crate::{
    bindings,
    cpumask::Cpumask,
    ffi::{
        c_int,
        c_void, //
    },
    task, //
};
use core::{
    cell::UnsafeCell,
    ptr,
    sync::atomic::{
        AtomicBool,
        AtomicU32,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

/// Runs `run` with every online CPU stopped and waits for it (C `stop_machine()`).
///
/// With `mask` left out, `run` runs on one online CPU with IRQs disabled while every other
/// online CPU spins with IRQs disabled; with a mask, it runs on each online CPU of the mask at
/// the same time. Returns the first error that `run` returned.
///
/// This sleeps and takes the CPU hotplug lock: call it in process context, without a spinlock,
/// a preemption-disabled region, an RCU read guard or the hotplug lock held, and not from a
/// [`cpuhp!`](crate::cpuhp) callback. Returns `EBUSY`, without stopping anything, when IRQs are
/// off or the preemption count is raised (a preemptible-RCU read section does not show there,
/// so it is not detected). `run` must not sleep.
///
/// ```ignore
/// // C: stop_machine(init_stop_handler, NULL, NULL);
/// cpu::stop_machine(None, &|| {
///     init_all_cpus();
///     Ok(())
/// })?;
/// ```
pub fn stop_machine<F: Fn() -> Result + Sync>(mask: Option<&Cpumask>, run: &F) -> Result {
    if !may_sleep() {
        return Err(EBUSY);
    }
    let mask = mask.map_or(ptr::null(), |mask| mask.as_raw().cast_const());
    // SAFETY: process context without atomic state, as checked above. stop_machine() waits for
    // every CPU to finish, so the borrows of run and mask outlive every use of the pointers;
    // F is Sync for the other CPUs.
    to_result(unsafe {
        bindings::shim_stop_machine(
            Some(stop_trampoline::<F>),
            ptr::from_ref(run).cast_mut().cast(),
            mask,
        )
    })
}

/// Runs `run` on `cpu` in its stopper thread and waits for it (C `stop_one_cpu()`).
///
/// `run` preempts every task of `cpu` and runs with preemption disabled: it must not sleep. If
/// `cpu` goes offline meanwhile, `run` may run partly or wholly on another CPU. Returns what
/// `run` returned; `ENOENT`, without running it, when `cpu` is offline; `EINVAL` when `cpu` is
/// not a possible CPU; `EBUSY` when IRQs are off or the preemption count is raised, where
/// waiting would sleep. Do not call it under an RCU read guard either: a preemptible-RCU read
/// section does not show in the check.
///
/// ```ignore
/// // C: stop_one_cpu(cpu, drain, NULL);
/// cpu::stop_one(cpu, &|| {
///     drain_this_cpu();
///     Ok(())
/// })?;
/// ```
pub fn stop_one<F: Fn() -> Result + Sync>(cpu: u32, run: &F) -> Result {
    if PossibleCpu::new(cpu).is_none() {
        return Err(EINVAL);
    }
    if !may_sleep() {
        return Err(EBUSY);
    }
    // SAFETY: cpu is possible and the context may sleep, as checked above. stop_one_cpu() waits
    // until run returned, so the borrow outlives every use of the pointer; F is Sync.
    to_result(unsafe {
        bindings::shim_stop_one_cpu(
            cpu,
            Some(stop_trampoline::<F>),
            ptr::from_ref(run).cast_mut().cast(),
        )
    })
}

fn may_sleep() -> bool {
    task::in_task() && !task::irqs_disabled() && task::preempt_count() == 0
}

/// # Safety
/// arg is the `&F` of a caller that waits until this call returns.
unsafe extern "C" fn stop_trampoline<F: Fn() -> Result + Sync>(arg: *mut c_void) -> c_int {
    // SAFETY: the waiting caller keeps the closure borrowed; F is Sync.
    let run = unsafe { &*arg.cast_const().cast::<F>() };
    match run() {
        Ok(()) => 0,
        Err(error) => error.to_errno(),
    }
}

/// The work of [`stop_one_nowait`] (C `struct cpu_stop_work`), one per pending request.
///
/// A work serves one CPU: the first request binds it to that request's CPU, and a request for
/// another CPU fails with `EINVAL`. Keep one per CPU in a per-CPU static, as C keeps
/// `rq->active_balance_work`, or a `static` for a single CPU. The work is pending from a
/// successful [`stop_one_nowait`] until the stopper starts its function; meanwhile
/// [`stop_one_nowait`] refuses to queue it again.
///
/// Before a module unloads, and in an `init` that fails after queueing, call
/// [`flush`](Self::flush) on each of its works: the stopper may still be running the module's
/// function after [`is_pending`](Self::is_pending) turned false.
pub struct StopWork {
    // struct cpu_stop_work: list_head (two words), fn, caller, arg, done. csrc/common.c checks
    // the size and the alignment.
    raw: UnsafeCell<[usize; 6]>,
    // Written only by the caller that set pending, read by the stopper before it clears it.
    run: UnsafeCell<Option<fn()>>,
    pending: AtomicBool,
    // The CPU that the first request bound the work to, `NEVER` before it. One stopper runs
    // every request of the work, in order, which is what `flush` relies on.
    cpu: AtomicU32,
}

// SAFETY: raw is written by stop_one_cpu_nowait() and the stopper under the protocol that
// pending enforces (one owner from queueing until the stopper starts the function); run is
// written by that owner only and read by the stopper before it releases pending.
unsafe impl Sync for StopWork {}

// SAFETY: a fresh work is idle: zero words, no function, clear flags and no CPU.
unsafe impl super::Plain for StopWork {}

impl StopWork {
    const NEVER: u32 = u32::MAX;

    /// An idle work, usable in a `static`.
    pub const fn new() -> Self {
        Self {
            raw: UnsafeCell::new([0; 6]),
            run: UnsafeCell::new(None),
            pending: AtomicBool::new(false),
            cpu: AtomicU32::new(Self::NEVER),
        }
    }

    /// Whether the work is queued and its function has not started yet.
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Waits until the stopper has returned from the function of every request queued before
    /// this call. C has no helper for it: it is a `stop_one_cpu()` of a no-op on the work's CPU,
    /// whose stopper runs its works in order, under `cpus_read_lock()`.
    ///
    /// Call it like [`stop_one`]: in process context, without a spinlock, a
    /// preemption-disabled region, an RCU read guard or the CPU hotplug lock, and not from a
    /// [`cpuhp!`](crate::cpuhp) callback or a stopper function. Returns `EBUSY`, without
    /// waiting, when IRQs are off or the preemption count is raised.
    ///
    /// ```ignore
    /// // C: stop_one_cpu(cpu, noop, NULL); in the module's exit, after the last
    /// //    stop_one_cpu_nowait(cpu, migrate, NULL, &work)
    /// WORK.flush()?;
    /// ```
    pub fn flush(&self) -> Result {
        let cpu = self.cpu.load(Ordering::Relaxed);
        if cpu == Self::NEVER {
            return Ok(());
        }
        if !may_sleep() {
            return Err(EBUSY);
        }
        // SAFETY: cpu was possible when stop_one_nowait() bound the work to it, and the context
        // may sleep, as checked above. Every request of the work went to this CPU's stopper.
        // Under cpus_read_lock() the CPU is online, with a stopper that runs its works in order,
        // or offline, with a stopper that ran every queued work before it parked
        // (cpu_stop_park() warns otherwise).
        to_result(unsafe { bindings::shim_stop_flush(cpu) })
    }
}

impl Default for StopWork {
    fn default() -> Self {
        Self::new()
    }
}

/// Queues `run` to the stopper of `cpu` and returns at once (C `stop_one_cpu_nowait()`).
///
/// `run` preempts every task of `cpu` and runs in its stopper thread with preemption disabled:
/// it must not sleep. The call works in any context but wakes the stopper thread, so the caller
/// must not hold a runqueue lock or a task's `pi_lock` (drop them first, as C does). Returns
/// `EBUSY` while `work` is still pending, `ENOENT` when the stopper of `cpu` is disabled (the
/// CPU is offline or going offline), `EINVAL` when `cpu` is not a possible CPU or not the CPU
/// that `work` serves; `run` then does not run.
///
/// ```ignore
/// // C: static DEFINE_PER_CPU(struct cpu_stop_work, work);
/// //    if (!stop_one_cpu_nowait(cpu, migrate, NULL, per_cpu_ptr(&work, cpu)))
/// //        undo();
/// lunar::per_cpu! {
///     WORK {
///         type: cpu::StopWork,
///         init: cpu::StopWork::new(),
///     },
/// }
///
/// if cpu::stop_one_nowait(cpu.id(), WORK.on(cpu), migrate).is_err() {
///     undo();
/// }
/// ```
pub fn stop_one_nowait(cpu: u32, work: &'static StopWork, run: fn()) -> Result {
    if PossibleCpu::new(cpu).is_none() {
        return Err(EINVAL);
    }
    match work
        .cpu
        .compare_exchange(StopWork::NEVER, cpu, Ordering::Relaxed, Ordering::Relaxed)
    {
        Ok(_) => {}
        Err(bound) if bound == cpu => {}
        Err(_) => return Err(EINVAL),
    }
    // Acquire pairs with the release in the trampoline: the stopper's reads of the previous
    // request happen before this caller rewrites the work.
    if work
        .pending
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return Err(EBUSY);
    }
    // SAFETY: setting pending made this caller the only writer; the stopper reads run only
    // after stop_one_cpu_nowait() queued the work below.
    unsafe { *work.run.get() = Some(run) };
    // SAFETY: cpu is possible. The work is 'static and unused: pending was clear, so no stopper
    // holds it, and it stays untouched until the trampoline starts. The trampoline matches
    // cpu_stop_fn_t and its argument is this 'static work.
    let queued = unsafe {
        bindings::shim_stop_one_cpu_nowait(
            cpu,
            Some(nowait_trampoline),
            ptr::from_ref(work).cast_mut().cast(),
            work.raw.get().cast(),
        )
    };
    if !queued {
        // The stopper is disabled and did not take the work.
        work.pending.store(false, Ordering::Release);
        return Err(ENOENT);
    }
    Ok(())
}

/// # Safety
/// arg is the `&'static StopWork` that stop_one_nowait() queued.
unsafe extern "C" fn nowait_trampoline(arg: *mut c_void) -> c_int {
    // SAFETY: stop_one_nowait() passed a 'static StopWork.
    let work = unsafe { &*arg.cast_const().cast::<StopWork>() };
    // SAFETY: pending is still set, so the queueing caller has finished its write and no
    // other caller writes run.
    let run = unsafe { *work.run.get() };
    // cpu_stopper_thread() unlinked the work under the stopper lock and read fn, arg, done and
    // caller before calling this function, and touches the work no more. Release orders those
    // reads and the read of run above before the next caller's rewrite of the work.
    work.pending.store(false, Ordering::Release);
    if let Some(run) = run {
        run();
    }
    0
}

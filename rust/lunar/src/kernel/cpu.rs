// SPDX-License-Identifier: GPL-2.0

//! CPU capacity, masks and current-task affinity.

use crate::{
    bindings,
    cpumask::{
        Cpumask,
        CpumaskVar, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

#[path = "cpu/per_cpu.rs"]
mod per_cpu;

pub use per_cpu::{
    CpuMaskRef,
    PerCpu,
    PerCpuOffset,
    PerCpuValue,
    PossibleCpu, //
};

/// Reads the current CPU index on arm64 while the caller pins execution to the CPU.
///
/// # Safety
/// The caller must prevent migration, for example by holding an IRQ-save raw spinlock.
#[cfg(CONFIG_ARM64)]
#[inline(always)]
pub unsafe fn current_cpu_id() -> u32 {
    let task: *const bindings::task_struct;
    // SAFETY: Linux keeps current in SP_EL0 while executing in the arm64 kernel.
    unsafe {
        core::arch::asm!("mrs {task}, sp_el0", task = out(reg) task,
                         options(nomem, nostack, preserves_flags));
    }
    // SAFETY: Current is live and pinned by the caller. The CPU field is a scalar snapshot.
    unsafe { core::ptr::addr_of!((*task).thread_info.cpu).read_volatile() }
}

/// Architectural capacity; returns zero for a CPU outside the system's CPU bound.
pub fn capacity(cpu: u32) -> usize {
    // SAFETY: both helpers require no lock; validate before indexing per-CPU storage.
    unsafe {
        if cpu >= bindings::shim_nr_cpu_ids() {
            return 0;
        }
        bindings::shim_cpu_capacity(cpu)
    }
}

/// Iterates boot-time possible CPUs. The mask does not require a hotplug read lock.
pub fn possible_cpus() -> impl Iterator<Item = u32> {
    PossibleCpus(0)
}

struct PossibleCpus(u32);

impl Iterator for PossibleCpus {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        // SAFETY: start is a CPU index or the bound; the helper never indexes start directly.
        let cpu = unsafe { bindings::shim_next_possible_cpu(self.0) };
        // SAFETY: immutable system bound.
        if cpu >= unsafe { bindings::shim_nr_cpu_ids() } {
            None
        } else {
            self.0 = cpu + 1;
            Some(cpu)
        }
    }
}

/// Takes an owned online-mask snapshot, holding CPU hotplug protection internally.
///
/// May allocate and sleep. Hotplug can change the online mask immediately afterwards.
pub fn online_mask() -> Result<CpumaskVar> {
    let mask = CpumaskVar::new_zero(GFP_KERNEL)?;
    // SAFETY: mask is exclusively owned and initialized; the helper holds cpus_read_lock.
    unsafe { bindings::shim_online_mask(mask.as_raw()) };
    Ok(mask)
}

/// Copies the online mask into owned storage with the original C cpumask_copy semantics.
///
/// This takes no hotplug lock and may race CPU hotplug; the result is only an approximate
/// snapshot, as in C callers that copy cpu_online_mask without hotplug protection.
pub fn copy_online_mask_relaxed(destination: &mut Cpumask) {
    // SAFETY: destination is exclusively owned; the C helper copies the live global mask
    // without creating Rust references to its concurrently changing words.
    unsafe {
        crate::compat::cpumask_copy(
            destination.as_raw(),
            core::ptr::addr_of!(bindings::__cpu_online_mask),
        );
    }
}

/// Sets current's affinity. Call in process context without scheduler or hotplug locks held.
pub fn set_current_affinity(mask: &Cpumask) -> Result {
    // SAFETY: mask remains readable throughout the synchronous call.
    to_result(unsafe { bindings::shim_set_current_affinity(mask.as_raw()) })
}

/// A CPU hotplug read section. The snapshot excludes CPU online and offline transitions.
#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
pub struct OnlineCpus(core::marker::PhantomData<*mut ()>);

#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
impl OnlineCpus {
    /// Copies the hotplug-protected online mask without allocating.
    pub fn copy_mask(&self, destination: &mut Cpumask) {
        copy_online_mask_relaxed(destination);
    }
}

#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
impl Drop for OnlineCpus {
    fn drop(&mut self) {
        // SAFETY: construction acquired the read lock on this task.
        unsafe { bindings::cpus_read_unlock() };
    }
}

/// Runs an operation with CPU hotplug held for reading. The closure may sleep, but must not
/// set task affinity or take the hotplug lock again. Use only in process context.
#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
pub fn with_online_cpus<R>(run: impl FnOnce(&OnlineCpus) -> R) -> R {
    // SAFETY: the guard balances acquisition, cannot leave the calling task, and is not exposed
    // by value to the supplied closure.
    unsafe { bindings::cpus_read_lock() };
    run(&OnlineCpus(core::marker::PhantomData))
}

/// Runs `run` on `cpu` and waits for it to finish (C `smp_call_function_single(.., 1)`).
///
/// `run` runs in hardirq context on that CPU, or with IRQs disabled when `cpu` is the calling
/// CPU: it must not sleep or take a lock that the caller holds. Returns `EBUSY`, without sending
/// anything, outside task context or with IRQs disabled, where waiting for the other CPU can
/// deadlock (C warns there and still sends); `ENXIO` when `cpu` is not online.
pub fn call_on(cpu: u32, run: &(impl Fn() + Sync)) -> Result {
    if !crate::task::in_task() || crate::task::irqs_disabled() {
        return Err(EBUSY);
    }
    call_on_raw(cpu, run)
}

fn call_on_raw<F: Fn() + Sync>(cpu: u32, run: &F) -> Result {
    // SAFETY: task context with IRQs enabled, as checked by the caller. The call waits, so the
    // borrow of run outlives every use of the info pointer; F is Sync for the other CPU.
    to_result(unsafe {
        bindings::smp_call_function_single(
            cpu as crate::ffi::c_int,
            Some(call_trampoline::<F>),
            core::ptr::from_ref(run).cast_mut().cast(),
            1,
        )
    })
}

/// # Safety
/// info is the `&F` of a caller that waits until this call returns.
unsafe extern "C" fn call_trampoline<F: Fn() + Sync>(info: *mut crate::ffi::c_void) {
    // SAFETY: the waiting caller keeps the closure borrowed; F is Sync.
    let run = unsafe { &*info.cast_const().cast::<F>() };
    run();
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
impl OnlineCpus {
    /// Runs `run` on every online CPU and waits for all of them (C `on_each_cpu(.., 1)`).
    ///
    /// `run` runs in hardirq context on the other CPUs and with IRQs disabled on the calling
    /// one: it must not sleep. Returns `EBUSY`, without running anything, outside task context
    /// or with IRQs disabled, where waiting for the other CPUs can deadlock.
    pub fn on_each(&self, run: &(impl Fn() + Sync)) -> Result {
        if !crate::task::in_task() || crate::task::irqs_disabled() {
            return Err(EBUSY);
        }
        self.on_each_raw(run);
        Ok(())
    }

    fn on_each_raw<F: Fn() + Sync>(&self, run: &F) {
        // SAFETY: task context with IRQs enabled, as checked by the caller; the hotplug read
        // lock that self proves keeps the online mask stable. The call waits, so the borrow of
        // run outlives every use of the info pointer.
        unsafe {
            bindings::on_each_cpu_cond_mask(
                None,
                Some(call_trampoline::<F>),
                core::ptr::from_ref(run).cast_mut().cast(),
                true,
                core::ptr::addr_of!(bindings::__cpu_online_mask),
            )
        };
    }

    /// Whether every present CPU is online (C `cpumask_equal(cpu_present_mask,
    /// cpu_online_mask)`), stable while this hotplug read section lasts.
    pub fn all_present(&self) -> bool {
        // SAFETY: the hotplug read lock that self proves is held; the helper only reads masks.
        unsafe { bindings::cpus_all_present() }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! The kernel's global CPU masks, and owned masks that can be a `static`.

use crate::{
    bindings,
    cpumask::{
        CpuId,
        Cpumask, //
    }, //
};
use core::ops::{
    Deref,
    DerefMut, //
};
use kernel::types::Opaque;

/// Borrows one of the kernel's global masks.
#[inline]
fn global(mask: *const bindings::cpumask) -> &'static Cpumask {
    // SAFETY: the global masks have static storage. Cpumask wraps the mask in `Opaque`, and every
    // read of it goes through C, so the kernel may change bits during the borrow, as it does.
    unsafe { Cpumask::as_ref(mask) }
}

/// The online CPUs (C `cpu_online_mask`), read without the CPU hotplug lock.
///
/// Every read sees the mask as it is at that moment: CPU hotplug can change it at any time, so a
/// result may be stale at once, as in C code that reads `cpu_online_mask` without
/// `cpus_read_lock()`. For a stable set, copy it inside `cpu::with_online_cpus`.
///
/// ```ignore
/// // C: cpumask_and(&available, &cpus_for_pipeline, cpu_online_mask);
/// available.and(&cpus_for_pipeline, lunar::cpumask::online());
/// ```
#[inline]
pub fn online() -> &'static Cpumask {
    global(core::ptr::addr_of!(bindings::__cpu_online_mask))
}

/// The possible CPUs (C `cpu_possible_mask`), fixed once the boot CPU has set it up.
///
/// ```ignore
/// // C: for_each_possible_cpu(cpu)
/// for cpu in lunar::cpumask::possible() {}
/// ```
#[inline]
pub fn possible() -> &'static Cpumask {
    global(core::ptr::addr_of!(bindings::__cpu_possible_mask))
}

/// The present CPUs (C `cpu_present_mask`), read without the CPU hotplug lock: stale at once
/// when a CPU is added or removed, as [`online`] is.
#[inline]
pub fn present() -> &'static Cpumask {
    global(core::ptr::addr_of!(bindings::__cpu_present_mask))
}

/// The active CPUs (C `cpu_active_mask`): online CPUs that the scheduler may place tasks on.
///
/// Read without the CPU hotplug lock and stale at once, as [`online`] is; a CPU leaves this mask
/// before it leaves the online mask.
///
/// ```ignore
/// // C: if (cpumask_test_cpu(cpu, p->cpus_ptr) && cpu_active(cpu))
/// if allowed.test(cpu) && lunar::cpumask::active().test(cpu) {}
/// ```
#[inline]
pub fn active() -> &'static Cpumask {
    global(core::ptr::addr_of!(bindings::__cpu_active_mask))
}

/// A full-size CPU mask (C `cpumask_t`) that can be a `static`.
///
/// [`Static::new`] is a `const fn`, so the mask can be a global like C's
/// `cpumask_t mask = CPU_MASK_NONE;`. Through a shared borrow, [`set`](Static::set) and
/// [`clear`](Static::clear) are atomic like C `cpumask_set_cpu()` and `cpumask_clear_cpu()`, and
/// every read of [`Cpumask`] works. Operations on the whole mask (`and`, `copy`, ...) need
/// `&mut`: put the mask inside a lock (`sync::RawSpin<cpumask::Static>`) and use them through the
/// guard, which C does with a lock beside the mask. The mask holds `NR_CPUS` bits on every
/// configuration and never allocates, also with `CONFIG_CPUMASK_OFFSTACK`.
///
/// ```ignore
/// // C: cpumask_t available_gold_cpus = CPU_MASK_NONE;
/// //    cpumask_set_cpu(cpu, &available_gold_cpus);
/// //    cpu = cpumask_first(&available_gold_cpus);
/// static GOLD: lunar::cpumask::Static = lunar::cpumask::Static::new();
/// GOLD.set(cpu);
/// let cpu = GOLD.first();
/// ```
#[repr(transparent)]
pub struct Static(Cpumask);

// SAFETY: a shared borrow only reads the mask or changes single bits with atomic C operations;
// every non-atomic write needs `&mut`. All accesses go through C on the `Opaque` mask.
unsafe impl Sync for Static {}

// SAFETY: a mask is its bits.
unsafe impl crate::cpu::Plain for Static {}

impl Static {
    /// A mask with no CPUs set (C `CPU_MASK_NONE`).
    pub const fn new() -> Self {
        // SAFETY: a cpumask is an array of words, for which all zero bits is the empty mask.
        Self(Cpumask(Opaque::new(unsafe { core::mem::zeroed() })))
    }

    /// Sets `cpu` atomically (C `cpumask_set_cpu()`).
    #[inline]
    pub fn set(&self, cpu: CpuId) {
        // SAFETY: the mask is valid for the call and the C operation is an atomic bit set.
        unsafe { bindings::shim_cpumask_set_atomic(u32::from(cpu), self.0.as_raw()) }
    }

    /// Clears `cpu` atomically (C `cpumask_clear_cpu()`).
    #[inline]
    pub fn clear(&self, cpu: CpuId) {
        // SAFETY: the mask is valid for the call and the C operation is an atomic bit clear.
        unsafe { bindings::shim_cpumask_clear_atomic(u32::from(cpu), self.0.as_raw()) }
    }
}

impl Default for Static {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for Static {
    type Target = Cpumask;

    #[inline]
    fn deref(&self) -> &Cpumask {
        &self.0
    }
}

impl DerefMut for Static {
    #[inline]
    fn deref_mut(&mut self) -> &mut Cpumask {
        &mut self.0
    }
}

// SPDX-License-Identifier: GPL-2.0
//! Same-task IRQ/preemption state retained while walking private scheduler groups.
use core::marker::PhantomData;

/// Saves IRQ state and disables preemption; dropping restores them in the stock order.
/// Never sleep while this guard exists. It cannot move to another task or CPU.
pub struct IrqPreemptGuard {
    flags: crate::ffi::c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl IrqPreemptGuard {
    /// Saves the current state. Nested guards restore their respective incoming IRQ state.
    #[must_use = "dropping the guard restores the state at once"]
    pub fn new() -> Self {
        Self {
            // SAFETY: The helper saves and disables IRQs and preemption on the current CPU,
            // requiring no pointers or prior IRQ state. This non-`Send` guard retains the flags
            // for its matching same-task restore in `Drop`.
            flags: unsafe { crate::bindings::irq_preempt_save() },
            _not_send: PhantomData,
        }
    }
}

impl Drop for IrqPreemptGuard {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard owns the corresponding saved IRQ/preemption state.
        unsafe { crate::bindings::irq_preempt_restore(self.flags) };
    }
}

/// Saves the IRQ state and disables IRQs on this CPU (C `local_irq_save`); dropping restores it
/// (`local_irq_restore`).
///
/// Never sleep while this guard exists. It cannot move to another task or CPU. Drop nested
/// guards in reverse order: dropping them in another order, or forgetting one, restores a stale
/// IRQ state (wrong, but not undefined behaviour). No lunar interface takes the guard as proof
/// that preemption is disabled.
///
/// ```ignore
/// // C: local_irq_save(flags); ...; local_irq_restore(flags);
/// let _irqs = lunar::sync::IrqSaveGuard::new();
/// ```
pub struct IrqSaveGuard {
    flags: crate::ffi::c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl IrqSaveGuard {
    /// Saves the current state and disables IRQs.
    #[must_use = "dropping the guard restores the IRQ state at once"]
    pub fn new() -> Self {
        Self {
            // SAFETY: the helper saves and disables IRQs on the current CPU and needs no prior
            // state. This non-`Send` guard keeps the flags for its same-task restore in `Drop`.
            flags: unsafe { crate::bindings::irq_save() },
            _not_send: PhantomData,
        }
    }
}

impl Drop for IrqSaveGuard {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard owns the IRQ state that new saved on this task and CPU.
        unsafe { crate::bindings::irq_restore(self.flags) };
    }
}

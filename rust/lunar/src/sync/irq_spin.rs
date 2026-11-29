// SPDX-License-Identifier: GPL-2.0

//! Scoped access to existing IRQ-save spin and reader-writer locks.

use crate::ffi::c_ulong;
use core::marker::PhantomData;
use kernel::bindings;

/// Holds a kernel spin or reader-writer lock and restores IRQ state on the same CPU.
#[must_use]
pub struct IrqSaveSpinGuard<Lock> {
    lock: *mut Lock,
    flags: c_ulong,
    unlock: unsafe extern "C" fn(*mut Lock, c_ulong),
    _local: PhantomData<*mut ()>,
}

impl<Lock> IrqSaveSpinGuard<Lock> {
    /// Acquires a lock through a matched IRQ-save/restore pair.
    ///
    /// # Safety
    /// The lock must be initialized and live until drop. The functions must implement the
    /// kernel's matching IRQ-save lock and IRQ-restore unlock for this type. The caller must
    /// follow lock ordering and must not sleep or context switch while the lock is held.
    #[inline(always)]
    pub unsafe fn acquire(
        lock: *mut Lock,
        acquire: unsafe extern "C" fn(*mut Lock) -> c_ulong,
        unlock: unsafe extern "C" fn(*mut Lock, c_ulong),
    ) -> Self {
        // SAFETY: The caller supplies the live kernel lock and matching acquire operation.
        let flags = unsafe { acquire(lock) };
        Self {
            lock,
            flags,
            unlock,
            _local: PhantomData,
        }
    }
}

#[cfg(all(
    CONFIG_SMP,
    not(CONFIG_INLINE_SPIN_LOCK_IRQSAVE),
    not(CONFIG_INLINE_SPIN_UNLOCK_IRQRESTORE)
))]
impl IrqSaveSpinGuard<bindings::raw_spinlock_t> {
    /// Uses the kernel's out-of-line raw IRQ-save spin operations directly.
    ///
    /// # Safety
    /// `lock` must meet the lifetime, initialization and lock ordering rules of `acquire`.
    #[inline(always)]
    pub unsafe fn raw(lock: *mut bindings::raw_spinlock_t) -> Self {
        // SAFETY: These are the matching kernel raw spinlock operations for this configuration.
        unsafe {
            Self::acquire(
                lock,
                bindings::_raw_spin_lock_irqsave,
                bindings::_raw_spin_unlock_irqrestore,
            )
        }
    }
}

impl<Lock> Drop for IrqSaveSpinGuard<Lock> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: This guard owns the lock and IRQ state and is confined to the acquiring CPU.
        unsafe { (self.unlock)(self.lock, self.flags) };
    }
}

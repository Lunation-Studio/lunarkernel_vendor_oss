// SPDX-License-Identifier: GPL-2.0

//! Once-initialized global spinlocks: plain, softirq-safe and IRQ-safe.

use crate::bindings;
use core::ffi::CStr;
use core::{
    cell::UnsafeCell,
    sync::atomic::{
        AtomicU8,
        Ordering, //
    }, //
};
use kernel::{
    prelude::*,
    types::Opaque, //
};

/// An address-stable kernel spinlock (`spinlock_t`) and the data it protects. Initialize it
/// before publishing any callbacks.
///
/// The lock mode is fixed when the lock is declared and every [`with`](Self::with) uses it:
///
/// | Declaration | C |
/// |---|---|
/// | `StaticSpin::<T>::new_plain(v)` | `spin_lock()` / `spin_unlock()` |
/// | `StaticSpin::<T>::new(v)` | `spin_lock_bh()` / `spin_unlock_bh()` |
/// | `StaticSpin::<T, true>::new(v)` | `spin_lock_irqsave()` / `spin_unlock_irqrestore()` |
///
/// ```ignore
/// static STATS: StaticSpin<Stats> = StaticSpin::new_plain(Stats::new());
///
/// STATS.init(c"stats_lock")?; // spin_lock_init(&stats_lock)
/// STATS.with(|stats| stats.count += 1); // spin_lock(&stats_lock); ...; spin_unlock(&stats_lock)
/// ```
///
/// A plain lock must only be taken where C could call `spin_lock()` on it: never from an
/// interrupt or softirq handler that can preempt a holder on the same CPU.
pub struct StaticSpin<T, const IRQ: bool = false> {
    ready: AtomicU8,
    plain: bool,
    lock: Opaque<bindings::spinlock>,
    key: Opaque<bindings::lock_class_key>,
    value: UnsafeCell<T>,
}

// SAFETY: All accesses to T are made under the same kernel lock with a consistent IRQ policy.
unsafe impl<T: Send, const IRQ: bool> Sync for StaticSpin<T, IRQ> {}

impl<T: 'static, const IRQ: bool> StaticSpin<T, IRQ> {
    /// Declares a global lock and its initial data without allocation. Without `IRQ` the lock
    /// disables softirqs (`spin_lock_bh()`), with it interrupts (`spin_lock_irqsave()`).
    pub const fn new(value: T) -> Self {
        Self::with_mode(value, false)
    }

    const fn with_mode(value: T, plain: bool) -> Self {
        Self {
            ready: AtomicU8::new(0),
            plain,
            lock: Opaque::uninit(),
            // Lockdep expects uninitialized memory for a statically allocated key (as the
            // kernel crate's `static_lock_class!`); it uses only the key's address.
            key: Opaque::uninit(),
            value: UnsafeCell::new(value),
        }
    }

    /// Initializes the kernel lock at its permanent address.
    pub fn init(&'static self, name: &'static CStr) -> Result {
        match self
            .ready
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
        {
            Ok(_) => (),
            Err(2) => return Ok(()),
            Err(_) => return Err(EBUSY),
        }
        // SAFETY: This caller exclusively initializes the address-stable lock and its key.
        unsafe {
            bindings::static_spin_init(self.lock.get(), name.as_ptr().cast(), self.key.get())
        };
        self.ready.store(2, Ordering::Release);
        Ok(())
    }

    /// Runs a non-sleeping operation under the lock. Panics if called before initialization.
    pub fn with<R>(&'static self, call: impl FnOnce(&mut T) -> R) -> R {
        assert_eq!(self.ready.load(Ordering::Acquire), 2);
        let lock = self.lock.get();
        // SAFETY: The ready state proves that this address-stable kernel lock is initialized.
        let guard = unsafe {
            if IRQ {
                Unlock {
                    lock,
                    mode: Mode::Irq(bindings::static_spin_lock_irqsave(lock)),
                }
            } else if self.plain {
                bindings::static_spin_lock(lock);
                Unlock {
                    lock,
                    mode: Mode::Plain,
                }
            } else {
                bindings::static_spin_lock_bh(lock);
                Unlock {
                    lock,
                    mode: Mode::Bh,
                }
            }
        };
        // SAFETY: The guard exclusively owns the lock. The borrow cannot escape the call.
        let result = call(unsafe { &mut *self.value.get() });
        drop(guard);
        result
    }
}

impl<T: 'static> StaticSpin<T, false> {
    /// Declares a global plain lock (`spin_lock()`, interrupts and softirqs stay enabled) and
    /// its initial data without allocation.
    pub const fn new_plain(value: T) -> Self {
        Self::with_mode(value, true)
    }
}

/// How the lock was taken, so that the unlock undoes exactly that.
enum Mode {
    Plain,
    Bh,
    Irq(crate::ffi::c_ulong),
}

struct Unlock {
    lock: *mut bindings::spinlock,
    mode: Mode,
}

impl Drop for Unlock {
    fn drop(&mut self) {
        // SAFETY: Unlock is confined to the scope that acquired the lock on this context, in
        // the recorded mode.
        unsafe {
            match self.mode {
                Mode::Plain => bindings::static_spin_unlock(self.lock),
                Mode::Bh => bindings::static_spin_unlock_bh(self.lock),
                Mode::Irq(flags) => bindings::static_spin_unlock_irqrestore(self.lock, flags),
            }
        }
    }
}

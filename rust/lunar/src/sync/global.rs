// SPDX-License-Identifier: GPL-2.0

//! Small, nonblocking global state with explicit exclusive guards.

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{
    Deref,
    DerefMut, //
};
use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};

/// Const-initialized state with a nonblocking exclusive access protocol.
///
/// `T: Send` permits ownership transfer between CPUs. A successful `try_lock`
/// acquires preceding writes; dropping the guard publishes writes with Release.
/// Guards borrow the global and cannot be sent between tasks. IRQ and atomic
/// callers may try once: contention, including synchronous reentry, returns None.
/// No method spins, sleeps, disables interrupts, or exposes an unguarded `&mut T`.
///
/// For example, a deferred request can use an atomic state to grant ownership of its slot.
/// Acquire the guard while the state grants ownership. Drop it before any operation that
/// could reenter the same code, such as reclaim or waking a thread.
pub struct Global<T> {
    held: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: all access to T is serialized by the acquire/release guard; T can move between CPUs.
unsafe impl<T: Send> Sync for Global<T> {}

impl<T> Global<T> {
    /// Initializes the state before any access, including static initialization.
    pub const fn new(value: T) -> Self {
        Self {
            held: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// Tries once to borrow the value exclusively. Reentrant calls return None.
    pub fn try_lock(&self) -> Option<GlobalGuard<'_, T>> {
        self.held
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        Some(GlobalGuard {
            global: self,
            _not_send: PhantomData,
        })
    }

    /// Accesses the value when the global itself is exclusively borrowed.
    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }
}

/// Exclusive access to a [`Global`], released when the guard is dropped.
pub struct GlobalGuard<'a, T> {
    global: &'a Global<T>,
    _not_send: PhantomData<*mut ()>,
}

impl<T> Deref for GlobalGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this guard owns the global's exclusive access until drop.
        unsafe { &*self.global.value.get() }
    }
}

impl<T> DerefMut for GlobalGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: only the successful guard can access the value, and self is exclusive.
        unsafe { &mut *self.global.value.get() }
    }
}

impl<T> Drop for GlobalGuard<'_, T> {
    fn drop(&mut self) {
        self.global.held.store(false, Ordering::Release);
    }
}

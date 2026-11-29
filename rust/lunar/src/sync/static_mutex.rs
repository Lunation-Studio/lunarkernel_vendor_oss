// SPDX-License-Identifier: GPL-2.0

//! A once-initialized, address-stable kernel mutex for module-global writer state.

use crate::bindings;
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    ops::{
        Deref,
        DerefMut, //
    },
    sync::atomic::{
        AtomicU8,
        Ordering, //
    }, //
};
use kernel::{
    prelude::*,
    str::CStr,
    types::Opaque, //
};

/// A global sleeping mutex with safe, checked initialization before publication.
///
/// Call init in module init before registering proc files or hooks. lock returns ENODEV
/// until initialization completes; concurrent initialization returns EBUSY. Repeated init
/// after success is a no-op. The mutex and its lockdep key never move after initialization.
/// Process context only; do not acquire from hooks or while holding an atomic-context lock.
/// The module must drain all users before unload, as for kernel::sync::Mutex.
/// This preserves unfairmem's sleeping writer serialization without serializing its readers.
pub struct StaticMutex<T> {
    state: AtomicU8,
    mutex: Opaque<bindings::mutex>,
    key: Opaque<bindings::lock_class_key>,
    value: UnsafeCell<T>,
}

// SAFETY: only initialized kernel-mutex guards access value, serializing ownership across CPUs.
unsafe impl<T: Send> Sync for StaticMutex<T> {}

impl<T: 'static> StaticMutex<T> {
    /// Declares uninitialized lock state and initialized data; no allocation is performed.
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicU8::new(0),
            mutex: Opaque::uninit(),
            key: Opaque::uninit(),
            value: UnsafeCell::new(value),
        }
    }

    /// Initializes once at a permanent address, before publishing callbacks. May not race lock use.
    ///
    /// A concurrent caller safely receives EBUSY; it may retry after initialization completes.
    pub fn init(&'static self, name: &'static CStr) -> Result {
        self.init_raw(name.as_char_ptr())
    }

    /// Initializes the same lock using a standard C string.
    #[inline]
    pub fn init_c(&'static self, name: &'static core::ffi::CStr) -> Result {
        self.init_raw(name.as_ptr().cast())
    }

    fn init_raw(&'static self, name: *const crate::ffi::c_char) -> Result {
        match self
            .state
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
        {
            Ok(_) => {}
            Err(2) => return Ok(()),
            Err(_) => return Err(EBUSY),
        }
        // SAFETY: state 1 exclusively owns initialization, no lock user can proceed yet;
        // the static borrow pins both objects. C lock_class_key has zero-initialized static
        // storage in DEFINE_MUTEX; __mutex_init initializes the mutex, name/key stay live.
        unsafe {
            core::ptr::write_bytes(self.key.get(), 0, 1);
            bindings::__mutex_init(self.mutex.get(), name, self.key.get());
        }
        self.state.store(2, Ordering::Release);
        Ok(())
    }

    /// Acquires the sleeping kernel mutex, or returns ENODEV if init has not completed.
    pub fn lock(&'static self) -> Result<StaticMutexGuard<T>> {
        if self.state.load(Ordering::Acquire) != 2 {
            return Err(ENODEV);
        }
        // SAFETY: the acquired ready state proves initialization at this permanent address.
        unsafe { bindings::mutex_lock(self.mutex.get()) };
        Ok(StaticMutexGuard {
            mutex: self,
            _not_send: PhantomData,
        })
    }
}

/// Exclusive access to a StaticMutex, released on the same task when dropped.
#[must_use]
pub struct StaticMutexGuard<T: 'static> {
    mutex: &'static StaticMutex<T>,
    _not_send: PhantomData<*mut ()>,
}

impl<T> Deref for StaticMutexGuard<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this guard holds the initialized C mutex for the borrow.
        unsafe { &*self.mutex.value.get() }
    }
}

impl<T> DerefMut for StaticMutexGuard<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this guard holds the C mutex, and the guard itself is exclusively borrowed.
        unsafe { &mut *self.mutex.value.get() }
    }
}

impl<T> Drop for StaticMutexGuard<T> {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard owns the initialized mutex on the current task.
        unsafe { bindings::mutex_unlock(self.mutex.mutex.get()) };
    }
}

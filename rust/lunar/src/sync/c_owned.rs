// SPDX-License-Identifier: GPL-2.0

//! Views of kernel locks and work items whose storage and lifetime C code owns.
//!
//! A C structure or global holds the object. Rust borrows it with `from_raw` and calls the same
//! kernel primitive that C code would call on it; lunar never allocates, moves or frees it. Guards
//! stay on the task that took the lock (they are not `Send`) and unlock in `Drop` with the
//! matching primitive, so the lock mode of a lock and its unlock never differ.
//!
//! | lunar | C |
//! |---|---|
//! | `SpinLock::init(name, key)` | `spin_lock_init()` |
//! | `SpinLock::lock()` / drop | `spin_lock()` / `spin_unlock()` |
//! | `SpinLock::lock_irqsave()` / drop | `spin_lock_irqsave()` / `spin_unlock_irqrestore()` |
//! | `RawSpinLock::init(name, key)` | `raw_spin_lock_init()` |
//! | `RawSpinLock::lock()` / drop | `raw_spin_lock()` / `raw_spin_unlock()` |
//! | `RawSpinLock::try_lock()` / drop | `raw_spin_trylock()` / `raw_spin_unlock()` |
//! | `RawSpinLock::lock_irq()` / drop | `raw_spin_lock_irq()` / `raw_spin_unlock_irq()` |
//! | `RawSpinLock::lock_irqsave()` / drop | `raw_spin_lock_irqsave()` / `raw_spin_unlock_irqrestore()` |
//! | `RwLock::init(name, key)` | `rwlock_init()` |
//! | `RwLock::read()` / drop | `read_lock()` / `read_unlock()` |
//! | `RwLock::read_irqsave()` / drop | `read_lock_irqsave()` / `read_unlock_irqrestore()` |
//! | `RwLock::write_irqsave()` / drop | `write_lock_irqsave()` / `write_unlock_irqrestore()` |
//! | `Mutex::init(name, key)`, `Mutex::destroy()` | `mutex_init()`, `mutex_destroy()` |
//! | `DelayedWork::init(run, name, work_key, timer_key)`, `DelayedWork::schedule(delay)` | `INIT_DELAYED_WORK()`, `schedule_delayed_work()` |
//!
//! `init` takes the lockdep name and class key that the C macro would make up at its call site
//! (`DelayedWork` takes two keys, for the work and for its timer); pass
//! `lunar::sync::static_lock_class!()` as each key. Without lockdep both are unused and the
//! lock is initialized exactly as the macro does.
//!
//! The guards call the C helpers of `csrc/sync.c` directly, never through a function pointer, so
//! no call is an indirect, kCFI-checked one. Where the kernel configuration makes the C macro of a
//! `RawSpinLock` or `RwLock` operation call the kernel's out-of-line `_raw_*` function (no
//! `CONFIG_INLINE_*` option for it, SMP, not `CONFIG_PREEMPT_RT` for reader-writer locks), the
//! guard calls that function itself, as the macro would.
//!
//! The raw spinlock guards implement [`Pinned`](crate::cpu::Pinned): a held raw spinlock keeps
//! preemption disabled, also on `CONFIG_PREEMPT_RT`. The `SpinLock` guards do not, because a
//! `spinlock_t` sleeps on `CONFIG_PREEMPT_RT`.
//!
//! ```ignore
//! // C: spin_lock(&task->alloc_lock); ...; spin_unlock(&task->alloc_lock);
//! // SAFETY: the task is live and its alloc_lock initialized.
//! let lock = unsafe { lunar::c_owned::SpinLock::from_raw(&raw mut (*task).alloc_lock) };
//! let _guard = lock.lock();
//! ```

use crate::{
    bindings,
    ffi::c_ulong,
    sync::LockClassKey, //
};
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    pin::Pin, //
};
use kernel::{
    types::Opaque, //
};

/// A lockdep class key with static storage: what `lunar::sync::static_lock_class!()` returns on
/// either branch (a reference on 6.12, a pinned reference on 6.18).
pub trait ClassKey: private::Sealed {
    /// The address of the key, which stays valid forever.
    fn key_ptr(self) -> *mut bindings::lock_class_key;
}

impl ClassKey for &'static LockClassKey {
    fn key_ptr(self) -> *mut bindings::lock_class_key {
        self.as_ptr()
    }
}

impl ClassKey for Pin<&'static LockClassKey> {
    fn key_ptr(self) -> *mut bindings::lock_class_key {
        self.get_ref().as_ptr()
    }
}

mod private {
    pub trait Sealed {}

    impl Sealed for &'static super::LockClassKey {}

    impl Sealed for core::pin::Pin<&'static super::LockClassKey> {}
}

/// A `spinlock_t` that C code owns.
#[repr(transparent)]
pub struct SpinLock(Opaque<bindings::spinlock>);

// SAFETY: A kernel spinlock is made to be shared and taken by several CPUs at once.
unsafe impl Sync for SpinLock {}

// SAFETY: The view holds no state of its own; the kernel lock does not belong to a task.
unsafe impl Send for SpinLock {}

impl SpinLock {
    /// Borrows the C lock at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to a `spinlock_t` that stays at its address for `'a`. The lock is initialized
    /// (by C, or by [`init`](Self::init) on this view) before it is taken.
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::spinlock) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque, which admits any bytes, and the caller
        // keeps the storage alive and in place for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The address of the C lock.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::spinlock {
        self.0.get()
    }

    /// Initializes the lock (C `spin_lock_init()`), with `name` and `key` for lockdep.
    ///
    /// # Safety
    /// No other CPU can reach the lock yet and nobody holds it.
    #[inline(always)]
    pub unsafe fn init(&self, name: &'static CStr, key: impl ClassKey) {
        // SAFETY: The caller has the lock to itself; name and key have static storage.
        unsafe { bindings::static_spin_init(self.0.get(), name.as_ptr().cast(), key.key_ptr()) };
    }

    /// Takes the lock (C `spin_lock()`); dropping the guard releases it (`spin_unlock()`).
    ///
    /// As in C, take it only where an interrupt or softirq handler that takes it too cannot
    /// preempt the holder on this CPU.
    #[inline(always)]
    pub fn lock(&self) -> SpinGuard<'_> {
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        unsafe { bindings::static_spin_lock(self.0.get()) };
        SpinGuard {
            lock: self,
            _not_send: PhantomData,
        }
    }

    /// Takes the lock with local interrupts saved and disabled (C `spin_lock_irqsave()`); dropping
    /// the guard releases it and restores them (`spin_unlock_irqrestore()`).
    #[inline(always)]
    pub fn lock_irqsave(&self) -> SpinIrqGuard<'_> {
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        let flags = unsafe { bindings::static_spin_lock_irqsave(self.0.get()) };
        SpinIrqGuard {
            lock: self,
            flags,
            _not_send: PhantomData,
        }
    }
}

/// A [`SpinLock`] taken with [`SpinLock::lock`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct SpinGuard<'a> {
    lock: &'a SpinLock,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for SpinGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: This guard took the lock with spin_lock() on this task, which it cannot leave.
        unsafe { bindings::static_spin_unlock(self.lock.0.get()) };
    }
}

/// A [`SpinLock`] taken with [`SpinLock::lock_irqsave`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct SpinIrqGuard<'a> {
    lock: &'a SpinLock,
    flags: c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for SpinIrqGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: This guard took the lock with spin_lock_irqsave() on this task and CPU, which it
        // cannot leave, and restores the flags saved then.
        unsafe { bindings::static_spin_unlock_irqrestore(self.lock.0.get(), self.flags) };
    }
}

/// A `raw_spinlock_t` that C code owns.
#[repr(transparent)]
pub struct RawSpinLock(Opaque<bindings::raw_spinlock>);

// SAFETY: A kernel raw spinlock is made to be shared and taken by several CPUs at once.
unsafe impl Sync for RawSpinLock {}

// SAFETY: The view holds no state of its own; the kernel lock does not belong to a task.
unsafe impl Send for RawSpinLock {}

impl RawSpinLock {
    /// Borrows the C lock at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to a `raw_spinlock_t` that stays at its address for `'a`. The lock is
    /// initialized (by C, or by [`init`](Self::init) on this view) before it is taken.
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::raw_spinlock) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque, which admits any bytes, and the caller
        // keeps the storage alive and in place for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The address of the C lock.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::raw_spinlock {
        self.0.get()
    }

    /// Initializes the lock (C `raw_spin_lock_init()`), with `name` and `key` for lockdep.
    ///
    /// # Safety
    /// No other CPU can reach the lock yet and nobody holds it.
    #[inline(always)]
    pub unsafe fn init(&self, name: &'static CStr, key: impl ClassKey) {
        // SAFETY: The caller has the lock to itself; name and key have static storage.
        unsafe {
            bindings::c_owned_raw_spin_init(self.0.get(), name.as_ptr().cast(), key.key_ptr())
        };
    }

    /// Takes the lock (C `raw_spin_lock()`); dropping the guard releases it
    /// (`raw_spin_unlock()`).
    ///
    /// As in C, take it only where an interrupt handler that takes it too cannot interrupt the
    /// holder on this CPU; otherwise use [`lock_irqsave`](Self::lock_irqsave).
    #[inline(always)]
    pub fn lock(&self) -> RawSpinGuard<'_> {
        let lock = self.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK)))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration raw_spin_lock() calls the out-of-line function.
        unsafe {
            bindings::_raw_spin_lock(lock)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK))))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        unsafe {
            bindings::c_owned_raw_spin_lock(lock)
        };
        RawSpinGuard {
            lock: self,
            _not_send: PhantomData,
        }
    }

    /// Takes the lock if it is free, without spinning (C `raw_spin_trylock()`); dropping the
    /// guard releases it (`raw_spin_unlock()`). Returns `None` when another holder has it.
    #[inline(always)]
    pub fn try_lock(&self) -> Option<RawSpinGuard<'_>> {
        let lock = self.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_TRYLOCK)))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration raw_spin_trylock() calls the out-of-line function.
        let taken = unsafe { bindings::_raw_spin_trylock(lock) } != 0;
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_TRYLOCK))))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        let taken = unsafe { bindings::c_owned_raw_spin_trylock(lock) };
        // Not then_some(): its argument is built, and dropped, unlocking, even when not taken.
        taken.then(|| RawSpinGuard {
            lock: self,
            _not_send: PhantomData,
        })
    }

    /// Takes the lock with local interrupts disabled (C `raw_spin_lock_irq()`); dropping the
    /// guard releases it and enables them (`raw_spin_unlock_irq()`).
    ///
    /// As in C, call it only with interrupts enabled: the drop enables them whatever their
    /// state was before. Where they may be disabled, use [`lock_irqsave`](Self::lock_irqsave).
    /// With lockdep (`CONFIG_PROVE_LOCKING`), a call with interrupts disabled warns, as C
    /// `lockdep_assert_irqs_enabled()`.
    #[inline(always)]
    pub fn lock_irq(&self) -> RawSpinIrqOffGuard<'_> {
        #[cfg(CONFIG_PROVE_LOCKING)]
        // SAFETY: the helper only checks this CPU's interrupt state.
        unsafe {
            bindings::lockdep_assert_irqs_enabled()
        };
        let lock = self.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK_IRQ)))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration raw_spin_lock_irq() calls the out-of-line function.
        unsafe {
            bindings::_raw_spin_lock_irq(lock)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK_IRQ))))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        unsafe {
            bindings::c_owned_raw_spin_lock_irq(lock)
        };
        RawSpinIrqOffGuard {
            lock: self,
            _not_send: PhantomData,
        }
    }

    /// Takes the lock with local interrupts saved and disabled (C `raw_spin_lock_irqsave()`);
    /// dropping the guard releases it and restores them (`raw_spin_unlock_irqrestore()`).
    #[inline(always)]
    pub fn lock_irqsave(&self) -> RawSpinIrqGuard<'_> {
        let lock = self.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK_IRQSAVE)))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration raw_spin_lock_irqsave() calls the out-of-line function.
        let flags = unsafe { bindings::_raw_spin_lock_irqsave(lock) };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_LOCK_IRQSAVE))))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        let flags = unsafe { bindings::c_owned_raw_spin_lock_irqsave(lock) };
        RawSpinIrqGuard {
            lock: self,
            flags,
            _not_send: PhantomData,
        }
    }
}

/// A [`RawSpinLock`] taken with [`RawSpinLock::lock_irqsave`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct RawSpinIrqGuard<'a> {
    lock: &'a RawSpinLock,
    flags: c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for RawSpinIrqGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_UNLOCK_IRQRESTORE)))]
        // SAFETY: This guard took the lock with raw_spin_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then. In this configuration
        // raw_spin_unlock_irqrestore() calls the out-of-line function.
        unsafe {
            bindings::_raw_spin_unlock_irqrestore(lock, self.flags)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_UNLOCK_IRQRESTORE))))]
        // SAFETY: This guard took the lock with raw_spin_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then.
        unsafe {
            bindings::c_owned_raw_spin_unlock_irqrestore(lock, self.flags)
        };
    }
}

/// An `rwlock_t` that C code owns.
#[repr(transparent)]
pub struct RwLock(Opaque<bindings::rwlock_t>);

// SAFETY: A kernel reader-writer lock is made to be shared and taken by several CPUs at once.
unsafe impl Sync for RwLock {}

// SAFETY: The view holds no state of its own; the kernel lock does not belong to a task.
unsafe impl Send for RwLock {}

impl RwLock {
    /// Borrows the C lock at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to an `rwlock_t` that stays at its address for `'a`. The lock is initialized
    /// (by C, or by [`init`](Self::init) on this view) before it is taken.
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::rwlock_t) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque, which admits any bytes, and the caller
        // keeps the storage alive and in place for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The address of the C lock.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::rwlock_t {
        self.0.get()
    }

    /// Initializes the lock (C `rwlock_init()`), with `name` and `key` for lockdep.
    ///
    /// # Safety
    /// No other CPU can reach the lock yet and nobody holds it.
    #[inline(always)]
    pub unsafe fn init(&self, name: &'static CStr, key: impl ClassKey) {
        // SAFETY: The caller has the lock to itself; name and key have static storage.
        unsafe { bindings::c_owned_rwlock_init(self.0.get(), name.as_ptr().cast(), key.key_ptr()) };
    }

    /// Takes the read side (C `read_lock()`); dropping the guard releases it (`read_unlock()`).
    #[inline(always)]
    pub fn read(&self) -> ReadGuard<'_> {
        let lock = self.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_PREEMPT_RT), not(CONFIG_INLINE_READ_LOCK)))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration read_lock() calls the out-of-line function.
        unsafe {
            bindings::_raw_read_lock(lock)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_PREEMPT_RT), not(CONFIG_INLINE_READ_LOCK))))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        unsafe {
            bindings::c_owned_read_lock(lock)
        };
        ReadGuard {
            lock: self,
            _not_send: PhantomData,
        }
    }

    /// Takes the read side with local interrupts saved and disabled (C `read_lock_irqsave()`);
    /// dropping the guard releases it and restores them (`read_unlock_irqrestore()`).
    #[inline(always)]
    pub fn read_irqsave(&self) -> ReadIrqGuard<'_> {
        let lock = self.0.get();
        #[cfg(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_READ_LOCK_IRQSAVE)
        ))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration read_lock_irqsave() calls the out-of-line function.
        let flags = unsafe { bindings::_raw_read_lock_irqsave(lock) };
        #[cfg(not(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_READ_LOCK_IRQSAVE)
        )))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        let flags = unsafe { bindings::c_owned_read_lock_irqsave(lock) };
        ReadIrqGuard {
            lock: self,
            flags,
            _not_send: PhantomData,
        }
    }

    /// Takes the write side with local interrupts saved and disabled (C `write_lock_irqsave()`);
    /// dropping the guard releases it and restores them (`write_unlock_irqrestore()`).
    #[inline(always)]
    pub fn write_irqsave(&self) -> WriteIrqGuard<'_> {
        let lock = self.0.get();
        #[cfg(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_WRITE_LOCK_IRQSAVE)
        ))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address. In this
        // configuration write_lock_irqsave() calls the out-of-line function.
        let flags = unsafe { bindings::_raw_write_lock_irqsave(lock) };
        #[cfg(not(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_WRITE_LOCK_IRQSAVE)
        )))]
        // SAFETY: from_raw's caller guaranteed an initialized lock at a stable address.
        let flags = unsafe { bindings::c_owned_write_lock_irqsave(lock) };
        WriteIrqGuard {
            lock: self,
            flags,
            _not_send: PhantomData,
        }
    }
}

/// The read side of an [`RwLock`], taken with [`RwLock::read`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct ReadGuard<'a> {
    lock: &'a RwLock,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for ReadGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_PREEMPT_RT), not(CONFIG_INLINE_READ_UNLOCK)))]
        // SAFETY: This guard took the read side with read_lock() on this task, which it cannot
        // leave. In this configuration read_unlock() calls the out-of-line function.
        unsafe {
            bindings::_raw_read_unlock(lock)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_PREEMPT_RT), not(CONFIG_INLINE_READ_UNLOCK))))]
        // SAFETY: This guard took the read side with read_lock() on this task, which it cannot
        // leave.
        unsafe {
            bindings::c_owned_read_unlock(lock)
        };
    }
}

/// The read side of an [`RwLock`], taken with [`RwLock::read_irqsave`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct ReadIrqGuard<'a> {
    lock: &'a RwLock,
    flags: c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for ReadIrqGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_READ_UNLOCK_IRQRESTORE)
        ))]
        // SAFETY: This guard took the read side with read_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then. In this configuration
        // read_unlock_irqrestore() calls the out-of-line function.
        unsafe {
            bindings::_raw_read_unlock_irqrestore(lock, self.flags)
        };
        #[cfg(not(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_READ_UNLOCK_IRQRESTORE)
        )))]
        // SAFETY: This guard took the read side with read_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then.
        unsafe {
            bindings::c_owned_read_unlock_irqrestore(lock, self.flags)
        };
    }
}

/// The write side of an [`RwLock`], taken with [`RwLock::write_irqsave`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct WriteIrqGuard<'a> {
    lock: &'a RwLock,
    flags: c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for WriteIrqGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_WRITE_UNLOCK_IRQRESTORE)
        ))]
        // SAFETY: This guard took the write side with write_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then. In this configuration
        // write_unlock_irqrestore() calls the out-of-line function.
        unsafe {
            bindings::_raw_write_unlock_irqrestore(lock, self.flags)
        };
        #[cfg(not(all(
            CONFIG_SMP,
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_WRITE_UNLOCK_IRQRESTORE)
        )))]
        // SAFETY: This guard took the write side with write_lock_irqsave() on this task and CPU,
        // which it cannot leave, and restores the flags saved then.
        unsafe {
            bindings::c_owned_write_unlock_irqrestore(lock, self.flags)
        };
    }
}

/// A `struct mutex` that C code owns: its initialization and destruction.
#[repr(transparent)]
pub struct Mutex(Opaque<bindings::mutex>);

// SAFETY: A kernel mutex is made to be shared by several tasks at once.
unsafe impl Sync for Mutex {}

// SAFETY: The view holds no state of its own; the kernel mutex does not belong to a task.
unsafe impl Send for Mutex {}

impl Mutex {
    /// Borrows the C mutex at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to a `struct mutex` that stays at its address for `'a`.
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::mutex) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque, which admits any bytes, and the caller
        // keeps the storage alive and in place for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The address of the C mutex.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::mutex {
        self.0.get()
    }

    /// Initializes the mutex (C `mutex_init()`), with `name` and `key` for lockdep.
    ///
    /// # Safety
    /// No other task can reach the mutex yet and nobody holds it.
    #[inline(always)]
    pub unsafe fn init(&self, name: &'static CStr, key: impl ClassKey) {
        // SAFETY: The caller has the mutex to itself; name and key have static storage.
        unsafe { bindings::c_owned_mutex_init(self.0.get(), name.as_ptr().cast(), key.key_ptr()) };
    }

    /// Marks the mutex as no longer in use (C `mutex_destroy()`).
    ///
    /// # Safety
    /// The mutex is initialized, nobody holds it and nobody takes it afterwards.
    #[inline(always)]
    pub unsafe fn destroy(&self) {
        // SAFETY: The caller guarantees an initialized, unused mutex.
        unsafe { bindings::c_owned_mutex_destroy(self.0.get()) };
    }
}

/// A `struct delayed_work` that C code owns.
#[repr(transparent)]
pub struct DelayedWork(Opaque<bindings::delayed_work>);

// SAFETY: The workqueue core serializes queueing of a work item from several CPUs.
unsafe impl Sync for DelayedWork {}

// SAFETY: The view holds no state of its own; the work item does not belong to a task.
unsafe impl Send for DelayedWork {}

impl DelayedWork {
    /// Borrows the C work item at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to a `struct delayed_work` that stays at its address for `'a` and after that
    /// until no queued or running instance of it remains. It is initialized (by C, or by
    /// [`init`](Self::init) on this view) before it is scheduled.
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::delayed_work) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque, which admits any bytes, and the caller
        // keeps the storage alive and in place for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The address of the C work item.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::delayed_work {
        self.0.get()
    }

    /// Initializes the work item to run `run` (C `INIT_DELAYED_WORK()`): `INIT_WORK()` and the
    /// IRQ-safe `delayed_work_timer_fn` timer that the macro expands to, with `name` and the
    /// lockdep keys `work_key` and `timer_key` that the macro would make up at its call site.
    ///
    /// # Safety
    /// The work item is not queued or running, and `run` is `Some` function that may be called
    /// with its embedded `work_struct` for as long as it can run.
    #[inline(always)]
    pub unsafe fn init(
        &self,
        run: bindings::work_func_t,
        name: &'static CStr,
        work_key: impl ClassKey,
        timer_key: impl ClassKey,
    ) {
        // SAFETY: The caller guarantees an idle work item and a valid function; name and keys
        // have static storage. Rust passes the kernel's own timer callback, whose identity the
        // workqueue core checks; taking its address in C would add a C-only kCFI typeid global
        // to the helper object.
        unsafe {
            bindings::c_owned_delayed_init(
                self.0.get(),
                run,
                Some(bindings::delayed_work_timer_fn),
                name.as_ptr().cast(),
                work_key.key_ptr(),
                timer_key.key_ptr(),
            )
        };
    }

    /// Queues the work item on the system workqueue after `delay` jiffies (C
    /// `schedule_delayed_work()`). Returns false when it was already queued.
    #[inline(always)]
    pub fn schedule(&self, delay: c_ulong) -> bool {
        // SAFETY: from_raw's caller guaranteed an initialized work item that outlives its runs.
        unsafe { bindings::c_owned_schedule_delayed_work(self.0.get(), delay) }
    }
}

// Keep new items after the original ones: the order of impls participates in Rust export names.

/// A [`RawSpinLock`] taken with [`RawSpinLock::lock`] or [`RawSpinLock::try_lock`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct RawSpinGuard<'a> {
    lock: &'a RawSpinLock,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for RawSpinGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(CONFIG_SMP, CONFIG_UNINLINE_SPIN_UNLOCK))]
        // SAFETY: This guard took the lock with raw_spin_lock() or raw_spin_trylock() on this
        // task, which it cannot leave. In this configuration raw_spin_unlock() calls the
        // out-of-line function.
        unsafe {
            bindings::_raw_spin_unlock(lock)
        };
        #[cfg(not(all(CONFIG_SMP, CONFIG_UNINLINE_SPIN_UNLOCK)))]
        // SAFETY: This guard took the lock with raw_spin_lock() or raw_spin_trylock() on this
        // task, which it cannot leave.
        unsafe {
            bindings::c_owned_raw_spin_unlock(lock)
        };
    }
}

/// A [`RawSpinLock`] taken with [`RawSpinLock::lock_irq`].
#[must_use = "dropping the guard releases the lock at once"]
pub struct RawSpinIrqOffGuard<'a> {
    lock: &'a RawSpinLock,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for RawSpinIrqOffGuard<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        let lock = self.lock.0.get();
        #[cfg(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_UNLOCK_IRQ)))]
        // SAFETY: This guard took the lock with raw_spin_lock_irq() on this task and CPU, which
        // it cannot leave. In this configuration raw_spin_unlock_irq() calls the out-of-line
        // function.
        unsafe {
            bindings::_raw_spin_unlock_irq(lock)
        };
        #[cfg(not(all(CONFIG_SMP, not(CONFIG_INLINE_SPIN_UNLOCK_IRQ))))]
        // SAFETY: This guard took the lock with raw_spin_lock_irq() on this task and CPU, which
        // it cannot leave.
        unsafe {
            bindings::c_owned_raw_spin_unlock_irq(lock)
        };
    }
}

impl crate::cpu::pinned::Sealed for RawSpinGuard<'_> {}

/// A held raw spinlock keeps preemption disabled.
impl crate::cpu::Pinned for RawSpinGuard<'_> {}

impl crate::cpu::pinned::Sealed for RawSpinIrqOffGuard<'_> {}

/// A held raw spinlock keeps preemption disabled.
impl crate::cpu::Pinned for RawSpinIrqOffGuard<'_> {}

impl crate::cpu::pinned::Sealed for RawSpinIrqGuard<'_> {}

/// A held raw spinlock keeps preemption disabled.
impl crate::cpu::Pinned for RawSpinIrqGuard<'_> {}

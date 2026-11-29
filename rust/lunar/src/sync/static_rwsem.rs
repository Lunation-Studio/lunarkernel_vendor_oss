// SPDX-License-Identifier: GPL-2.0
//! Permanent, once-initialized rwsem for foreign callback registries.
use crate::bindings;
use core::{
    marker::PhantomData,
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

/// A permanent process-context rwsem, usable before module init on first acquisition.
pub struct StaticRwsem {
    state: AtomicU8,
    sem: Opaque<bindings::rw_semaphore>,
    key: Opaque<bindings::lock_class_key>,
}

// SAFETY: kernel rwsem operations serialize access; initialization is published with Release.
unsafe impl Sync for StaticRwsem {}

impl StaticRwsem {
    /// Declares an uninitialized, permanently addressed lock.
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(0),
            sem: Opaque::uninit(),
            key: Opaque::uninit(),
        }
    }

    /// Initializes once, or waits for a concurrent first acquisition to finish.
    /// A later explicit module init never resets registrations or the live lock.
    pub fn init(&'static self, name: &'static CStr) -> Result {
        // Initialization does not sleep. Disable local IRQs/preemption before claiming state 1:
        // an early provider (or a higher-priority task) must not spin behind a preempted owner.
        let _guard = crate::sync::IrqPreemptGuard::new();
        loop {
            match self
                .state
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(2) => return Ok(()),
                Err(_) => core::hint::spin_loop(),
            }
        }
        // SAFETY: state 1 excludes every lock user; sem, key and name have permanent addresses.
        unsafe {
            core::ptr::write_bytes(self.key.get(), 0, 1);
            bindings::__init_rwsem(self.sem.get(), name.as_char_ptr(), self.key.get());
        }
        self.state.store(2, Ordering::Release);
        Ok(())
    }

    /// Acquires the sleeping lock in read mode.
    pub fn read(&'static self) -> Result<RwsemGuard> {
        self.lock(false)
    }

    /// Acquires the sleeping lock in write mode.
    pub fn write(&'static self) -> Result<RwsemGuard> {
        self.lock(true)
    }

    fn lock(&'static self, write: bool) -> Result<RwsemGuard> {
        if self.state.load(Ordering::Acquire) != 2 {
            self.init(kernel::c_str!("lunar_static_rwsem"))?;
        }
        // SAFETY: Acquire observed full initialization, and the lock cannot move.
        unsafe {
            if write {
                bindings::down_write(self.sem.get())
            } else {
                bindings::down_read(self.sem.get())
            }
        }
        Ok(RwsemGuard {
            lock: self,
            write,
            _not_send: PhantomData,
        })
    }
}

/// A same-task lock guard, retaining the lock until drop.
pub struct RwsemGuard {
    lock: &'static StaticRwsem,
    write: bool,
    _not_send: PhantomData<*mut ()>,
}

impl Drop for RwsemGuard {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard owns exactly the acquisition described by write.
        unsafe {
            if self.write {
                bindings::up_write(self.lock.sem.get())
            } else {
                bindings::up_read(self.lock.sem.get())
            }
        }
    }
}

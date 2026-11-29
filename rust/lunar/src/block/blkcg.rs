// SPDX-License-Identifier: GPL-2.0

//! Registration and configuration lifetimes for a block cgroup policy.

use super::views::Queue;
use crate::bindings;
use crate::bindings::{
    blkcg_activate_policy,
    blkcg_deactivate_policy,
    blkcg_policy_register,
    blkcg_policy_unregister,
    blkg_conf_exit,
    blkg_conf_init,
    blkg_conf_prep, //
};
use crate::ffi::c_char;
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    mem::MaybeUninit,
    sync::atomic::{
        AtomicBool,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

/// Stable backing storage for a native blkcg policy and its assigned policy id.
pub struct Policy {
    raw: UnsafeCell<bindings::blkcg_policy>,
    claimed: AtomicBool,
}

// SAFETY: a claim owns registration and the blkcg core serializes published table mutations.
unsafe impl Sync for Policy {}

impl Policy {
    /// Creates storage containing the native policy callback table.
    pub const fn new(raw: bindings::blkcg_policy) -> Self {
        Self {
            raw: UnsafeCell::new(raw),
            claimed: AtomicBool::new(false),
        }
    }

    /// Returns the native policy address for callback-local policy operations.
    pub fn as_ptr(&self) -> *mut bindings::blkcg_policy {
        self.raw.get()
    }

    /// Publishes this policy and registers its cgroup files.
    ///
    /// # Safety
    /// The table must satisfy blkcg's callbacks and use writable static cftype arrays with
    /// a zero sentinel. Drop the registration only after every disk has deactivated it.
    pub unsafe fn register(&'static self) -> Result<Registration> {
        if self.claimed.swap(true, Ordering::Acquire) {
            return Err(EBUSY);
        }
        // SAFETY: the claim gives this registration exclusive access to the native table.
        let result = to_result(unsafe { blkcg_policy_register(self.as_ptr()) });
        if let Err(error) = result {
            self.claimed.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(Registration(self))
    }

    /// Activates the registered policy for a disk during scheduler setup.
    ///
    /// # Safety
    /// The disk is live; the caller serializes activation with deactivation and registration.
    pub unsafe fn activate(&self, queue: Queue<'_>) -> Result {
        // SAFETY: the caller retains both objects and serializes the operation in process context.
        to_result(unsafe { blkcg_activate_policy(queue.disk(), self.as_ptr()) })
    }

    /// Deactivates the policy after the scheduler's I/O users have drained.
    ///
    /// # Safety
    /// The policy must have been activated by this caller, and the disk must remain live.
    pub unsafe fn deactivate(&self, queue: Queue<'_>) {
        // SAFETY: the caller excludes activation and deregistration, and retains the disk.
        unsafe { blkcg_deactivate_policy(queue.disk(), self.as_ptr()) };
    }
}

/// Owns a successful blkcg policy registration.
pub struct Registration(&'static Policy);

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: all disk uses have drained; this guard owns the one registration.
        unsafe { blkcg_policy_unregister(self.0.as_ptr()) };
        self.0.claimed.store(false, Ordering::Release);
    }
}

/// Holds the device, configuration and queue locks after a successful per-device preparation.
///
/// This borrows the kernfs buffer and does not release ownership to the policy implementation.
pub struct Config<'a> {
    raw: bindings::blkg_conf_ctx,
    input: PhantomData<&'a mut [u8]>,
}

impl<'a> Config<'a> {
    /// Prepares a native per-cgroup/per-disk write.
    ///
    /// # Safety
    /// `cg` is retained by the active kernfs operation, `policy` is registered, and `input`
    /// is exclusively writable and NUL-terminated through `'a`. Run in process context.
    pub unsafe fn prepare(
        cg: *mut bindings::blkcg,
        policy: &Policy,
        input: *mut c_char,
    ) -> Result<Self> {
        let mut raw = MaybeUninit::<bindings::blkg_conf_ctx>::uninit();
        // SAFETY: init writes the complete context. On every prep result the initialized
        // context can be passed to exit; its blkg/bdev fields track the resources still held.
        unsafe {
            blkg_conf_init(raw.as_mut_ptr(), input);
            let mut conf = Self {
                raw: raw.assume_init(),
                input: PhantomData,
            };
            to_result(blkg_conf_prep(cg, policy.as_ptr(), &mut conf.raw))?;
            Ok(conf)
        }
    }

    /// Returns the terminated input after MAJ:MIN. It is borrowed until this guard is dropped.
    pub fn body(&mut self) -> *mut c_char {
        self.raw.body
    }

    /// Returns the live association protected by the queue lock, without transferring ownership.
    pub fn group(&self) -> *mut bindings::blkcg_gq {
        self.raw.blkg
    }
}

impl Drop for Config<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard holds the initialized context and exclusively releases its pins/locks.
        unsafe { blkg_conf_exit(&mut self.raw) };
    }
}

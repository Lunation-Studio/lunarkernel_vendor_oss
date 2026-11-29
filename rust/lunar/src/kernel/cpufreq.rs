// SPDX-License-Identifier: GPL-2.0

//! Counted CPU-frequency policies, implemented identically on both branches.
//!
//! `PolicyRef` operations require process context and may sleep. Field/table reads take the
//! policy's read semaphore internally; the caller must not hold it or a lock its writer needs.
//! The governor adapter borrows a policy already protected by the CPUFreq lifecycle.

#[cfg(CONFIG_CPU_FREQ)]
#[path = "cpufreq/governor.rs"]
pub mod governor;

use crate::{
    bindings,
    cpumask::CpumaskVar, //
};
use core::ptr::NonNull;
use kernel::prelude::*;

/// Owns a `cpufreq_cpu_get` reference, released with `cpufreq_cpu_put` on drop.
pub struct PolicyRef(NonNull<bindings::cpufreq_policy>);

// SAFETY: the counted policy may be put on any task; all field access is under its semaphore.
unsafe impl Send for PolicyRef {}

// SAFETY: all queries acquire the policy semaphore internally.
unsafe impl Sync for PolicyRef {}

impl PolicyRef {
    /// Gets a policy for a CPU, or `None` when no driver/policy exists (including QEMU).
    pub fn get(cpu: u32) -> Option<Self> {
        // SAFETY: the helper validates cpu and takes a reference before returning.
        NonNull::new(unsafe { bindings::shim_cpufreq_get(cpu) }).map(Self)
    }

    /// Policy hardware maximum frequency, in kHz.
    pub fn cpuinfo_max_freq(&self) -> u32 {
        // SAFETY: self owns a live policy reference; helper acquires the semaphore.
        unsafe { bindings::shim_cpufreq_max(self.0.as_ptr()) }
    }

    /// Policy hardware minimum frequency, in kHz.
    pub fn cpuinfo_min_freq(&self) -> u32 {
        // SAFETY: self owns a live policy reference; helper acquires the semaphore.
        unsafe { bindings::shim_cpufreq_min(self.0.as_ptr()) }
    }

    /// Copies the related-CPU mask while holding the policy's read semaphore.
    pub fn related_cpus(&self) -> Result<CpumaskVar> {
        let mask = CpumaskVar::new_zero(GFP_KERNEL)?;
        // SAFETY: self holds a reference; mask is exclusively owned and initialized.
        unsafe { bindings::shim_cpufreq_cpus(self.0.as_ptr(), mask.as_raw()) };
        Ok(mask)
    }

    /// Copies the related-CPU mask into caller-owned storage, without allocating.
    #[inline]
    pub fn copy_related_cpus(&self, mask: &mut crate::cpumask::Cpumask) {
        // SAFETY: self holds a reference and the destination is exclusively owned.
        unsafe { bindings::shim_cpufreq_cpus(self.0.as_ptr(), mask.as_raw()) };
    }

    /// Iterates valid table entries in kHz, skipping invalid entries and the end marker.
    ///
    /// Each step samples under the policy's read semaphore; a policy update between steps can
    /// change the table. No table pointer escapes that protection.
    pub fn freq_table(&self) -> impl Iterator<Item = u32> + '_ {
        Frequencies {
            policy: self,
            index: 0,
            done: false,
        }
    }
}

impl Drop for PolicyRef {
    fn drop(&mut self) {
        // SAFETY: releases exactly the reference obtained by get.
        unsafe { bindings::shim_cpufreq_put(self.0.as_ptr()) };
    }
}

struct Frequencies<'a> {
    policy: &'a PolicyRef,
    index: usize,
    done: bool,
}

impl Iterator for Frequencies<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.done {
            return None;
        }
        let mut freq = 0;
        // SAFETY: the policy reference is live and both output pointers are exclusive locals.
        if unsafe {
            bindings::shim_cpufreq_next(self.policy.0.as_ptr(), &mut self.index, &mut freq)
        } {
            Some(freq)
        } else {
            self.done = true;
            None
        }
    }
}

/// A frequency constraint, removed before its owning policy reference is released.
///
/// Creation/update/removal may sleep. An exclusive borrow serializes updates to this request;
/// separate requests and policy teardown are serialized by the kernel QoS framework.
pub struct Request {
    request: NonNull<crate::ffi::c_void>,
    policy: PolicyRef,
}

// SAFETY: the heap request never moves; its policy reference travels with its unique owner.
unsafe impl Send for Request {}

// SAFETY: updates require &mut; shared access only queries the retained policy.
unsafe impl Sync for Request {}

/// The bound applied to the policy's frequency constraints.
pub enum Limit {
    /// A minimum frequency.
    Minimum,
    /// A maximum frequency.
    Maximum,
}

impl PolicyRef {
    /// Samples the representative CPU under the policy semaphore.
    pub fn cpu(&self) -> u32 {
        // SAFETY: the owned reference retains policy; the helper locks its semaphore.
        unsafe { bindings::policy_cpu(self.0.as_ptr()) }
    }

    /// Samples CPUs 0..31 of the related mask, under the policy semaphore.
    pub fn related_low32(&self) -> u32 {
        // SAFETY: the owned reference retains policy; C copies the word under its semaphore.
        unsafe { bindings::policy_related(self.0.as_ptr()) }
    }

    /// Counts valid entries only while the policy is active, under its read semaphore.
    pub fn frequency_count(&self) -> u32 {
        // SAFETY: the policy is counted; table storage is never used after unlocking.
        unsafe { bindings::policy_frequency_count(self.0.as_ptr()) }
    }

    /// Samples one valid table entry, or zero if inactive/missing/out of range.
    /// Each call re-reads the table under the semaphore, allowing driver teardown between calls.
    pub fn frequency(&self, index: u32) -> u32 {
        // SAFETY: C validates the table and index while excluding the driver's exit path.
        unsafe { bindings::policy_frequency(self.0.as_ptr(), index) }
    }

    /// Adds a constraint, transferring this counted reference into the returned request.
    pub fn into_request(self, limit: Limit, value: i32) -> Result<Request> {
        // SAFETY: self pins the constraints; C returns a uniquely allocated, registered request
        // or an ERR_PTR, and rolls back allocation on an add failure.
        let raw = kernel::error::from_err_ptr(unsafe {
            bindings::freq_qos_add(self.0.as_ptr(), matches!(limit, Limit::Minimum), value)
        })?;
        Ok(Request {
            request: NonNull::new(raw).ok_or(ENOMEM)?,
            policy: self,
        })
    }
}

impl Request {
    /// The counted policy to which this request belongs.
    pub fn policy(&self) -> &PolicyRef {
        &self.policy
    }

    /// Changes this request, retaining the kernel's negative-error/nonnegative-change semantics.
    pub fn update(&mut self, value: i32) -> Result<bool> {
        // SAFETY: the registered request and policy are owned; &mut excludes other updates.
        let result = unsafe { bindings::freq_qos_update(self.request.as_ptr(), value) };
        kernel::error::to_result(result)?;
        Ok(result != 0)
    }

    /// Removes the constraint now; consuming self enforces exactly-once removal.
    pub fn remove(self) {
        drop(self);
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: this is the sole registered owner; policy is still live until after drop.
        unsafe { bindings::freq_qos_remove(self.request.as_ptr()) };
    }
}

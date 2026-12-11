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
    /// change the table. No table pointer escapes that protection. Yields nothing while the
    /// policy is inactive.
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

    /// The current frequency in kHz (`cpufreq_quick_get(policy->cpu)`), 0 when unknown.
    ///
    /// Takes no policy semaphore, so it may run under a lock that the semaphore's holders wait
    /// for. It samples `policy->cpu` once; when that CPU has just left the policy the result is
    /// 0, or that CPU's reading from a setpolicy driver.
    #[cfg(CONFIG_CPU_FREQ)]
    pub fn cur_freq(&self) -> u32 {
        // SAFETY: the counted reference keeps the policy allocated.
        let cpu = unsafe { policy_cpu_once(self.0) };
        // SAFETY: an exported function that validates the CPU and takes its own reference.
        unsafe { bindings::cpufreq_quick_get(cpu) }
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

/// A policy borrowed for one [`PolicyObserver`] callback.
#[cfg(CONFIG_CPU_FREQ)]
pub struct Policy<'a> {
    raw: NonNull<bindings::cpufreq_policy>,
    _callback: core::marker::PhantomData<&'a bindings::cpufreq_policy>,
}

#[cfg(CONFIG_CPU_FREQ)]
impl Policy<'_> {
    /// The managing CPU (`policy->cpu`).
    pub fn cpu(&self) -> u32 {
        // SAFETY: the notifier chain keeps the policy allocated for the callback.
        unsafe { policy_cpu_once(self.raw) }
    }

    /// Whether `policy` counts a reference on this policy.
    pub fn same_as(&self, policy: &PolicyRef) -> bool {
        self.raw == policy.0
    }
}

#[cfg(CONFIG_CPU_FREQ)]
impl<'a> Policy<'a> {
    /// Borrows the policy that a hook table entry passes to its callback.
    ///
    /// # Safety
    ///
    /// `raw` is non-NULL and the policy stays allocated for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw(raw: *mut bindings::cpufreq_policy) -> Self {
        Self {
            // SAFETY: the caller passes a non-NULL policy.
            raw: unsafe { NonNull::new_unchecked(raw) },
            _callback: core::marker::PhantomData,
        }
    }
}

/// `policy->cpu`, one relaxed load without the policy semaphore. CPUFreq writes it under the
/// semaphore (for writing), so the value may be one that is changing; nothing else is read.
///
/// # Safety
///
/// `raw` must point to an allocated `cpufreq_policy` for the duration of the call.
#[cfg(CONFIG_CPU_FREQ)]
unsafe fn policy_cpu_once(raw: NonNull<bindings::cpufreq_policy>) -> u32 {
    let offset = bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_CPU as usize;
    // SAFETY: per the caller the policy is allocated; the generated offset names its aligned
    // `unsigned int cpu`, which every writer stores whole.
    unsafe { core::sync::atomic::AtomicU32::from_ptr(raw.as_ptr().cast::<u8>().add(offset).cast()) }
        .load(core::sync::atomic::Ordering::Relaxed)
}

/// A listener of the CPUFreq policy notifier (`CPUFREQ_POLICY_NOTIFIER`).
///
/// Both callbacks run in process context under the chain's read semaphore and may sleep, but
/// must not register or drop a [`PolicyNotifier`].
#[cfg(CONFIG_CPU_FREQ)]
pub trait PolicyObserver: Send + Sync + 'static {
    /// `CPUFREQ_CREATE_POLICY`: a new policy is ready. CPUFreq holds the policy's semaphore for
    /// writing and the CPU hotplug lock, so this must neither query the policy through a
    /// [`PolicyRef`] nor wait for anything that does; queue work instead.
    fn create(&self, _policy: &Policy<'_>) {}

    /// `CPUFREQ_REMOVE_POLICY`: the policy is about to be freed and `PolicyRef::get` no longer
    /// finds it. Drop every [`PolicyRef`] and [`Request`] on it before returning: freeing waits
    /// for the last reference. CPUFreq may hold the CPU hotplug lock (driver unregister).
    ///
    /// Only a policy that reached `create` gets this call. A policy whose bring-up fails before
    /// that is freed without it, while `PolicyRef::get` may already have found it: keep no
    /// reference to a policy that is inactive (its table reads empty once the semaphore is
    /// free).
    fn remove(&self, _policy: &Policy<'_>) {}
}

#[cfg(CONFIG_CPU_FREQ)]
#[repr(C)]
struct NotifierData<T> {
    nb: kernel::types::Opaque<bindings::notifier_block>,
    data: T,
}

/// Owns a CPUFreq policy notifier registration (`cpufreq_register_notifier(nb,
/// CPUFREQ_POLICY_NOTIFIER)`) and its data.
///
/// Register and drop in process context, never from a callback of the chain. Drop unregisters
/// and waits for running callbacks before the data goes away.
///
/// ```ignore
/// // C: cpufreq_register_notifier(&nb, CPUFREQ_POLICY_NOTIFIER) with a notifier_call that
/// // switches on CPUFREQ_CREATE_POLICY and CPUFREQ_REMOVE_POLICY.
/// struct Watch(DelayedWork<Attach>);
/// impl PolicyObserver for Watch {
///     fn create(&self, _: &Policy<'_>) {
///         self.0.schedule(0);
///     }
/// }
/// let notifier = PolicyNotifier::new(Watch(attach))?;
/// ```
#[cfg(CONFIG_CPU_FREQ)]
pub struct PolicyNotifier<T: PolicyObserver>(KBox<NotifierData<T>>);

// SAFETY: T is Send+Sync; the notifier allocation is pinned and the chain serializes removal.
#[cfg(CONFIG_CPU_FREQ)]
unsafe impl<T: PolicyObserver> Send for PolicyNotifier<T> {}

// SAFETY: the chain synchronizes callbacks and all callback state is Sync.
#[cfg(CONFIG_CPU_FREQ)]
unsafe impl<T: PolicyObserver> Sync for PolicyNotifier<T> {}

#[cfg(CONFIG_CPU_FREQ)]
impl<T: PolicyObserver> PolicyNotifier<T> {
    /// Registers a listener. The data is retained until unregistering finishes.
    pub fn new(data: T) -> Result<Self> {
        let item = KBox::new(
            NotifierData {
                nb: kernel::types::Opaque::uninit(),
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: the storage is unpublished; the callback is monomorphized for this exact
        // allocation, and nothing is retained if registration fails.
        unsafe {
            core::ptr::write(
                item.nb.get(),
                bindings::notifier_block {
                    notifier_call: Some(policy_event::<T>),
                    next: core::ptr::null_mut(),
                    priority: 0,
                },
            );
            kernel::error::to_result(bindings::cpufreq_register_notifier(
                item.nb.get(),
                bindings::CPUFREQ_POLICY_NOTIFIER,
            ))?;
        }
        Ok(Self(item))
    }
}

#[cfg(CONFIG_CPU_FREQ)]
impl<T: PolicyObserver> Drop for PolicyNotifier<T> {
    fn drop(&mut self) {
        // SAFETY: this object owns one registered notifier; blocking-chain removal waits for
        // running callbacks.
        unsafe {
            bindings::cpufreq_unregister_notifier(
                self.0.nb.get(),
                bindings::CPUFREQ_POLICY_NOTIFIER,
            )
        };
    }
}

/// # Safety
/// `nb` belongs to a registered `NotifierData<T>`; `data` is the chain's policy.
#[cfg(CONFIG_CPU_FREQ)]
unsafe extern "C" fn policy_event<T: PolicyObserver>(
    nb: *mut bindings::notifier_block,
    event: crate::ffi::c_ulong,
    data: *mut crate::ffi::c_void,
) -> crate::ffi::c_int {
    // SAFETY: the notifier is the first repr(C) field and unregistering waits for this call.
    // C changes only nb, whose Opaque storage is an UnsafeCell; the data is shared as Sync.
    let item = unsafe { &*nb.cast::<NotifierData<T>>() };
    let Some(raw) = NonNull::new(data.cast::<bindings::cpufreq_policy>()) else {
        return bindings::NOTIFY_DONE as crate::ffi::c_int;
    };
    let policy = Policy {
        raw,
        _callback: core::marker::PhantomData,
    };
    if event == bindings::CPUFREQ_CREATE_POLICY as crate::ffi::c_ulong {
        item.data.create(&policy);
    } else if event == bindings::CPUFREQ_REMOVE_POLICY as crate::ffi::c_ulong {
        item.data.remove(&policy);
    }
    bindings::NOTIFY_DONE as crate::ffi::c_int
}

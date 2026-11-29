// SPDX-License-Identifier: GPL-2.0

//! Registration and borrowed policies for CPUFreq governors.

use crate::ffi::c_void;
use crate::{
    bindings,
    cpu::CpuMaskRef,
    sync::read_once, //
};
use core::{
    cell::UnsafeCell,
    ffi::CStr,
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicU32,
        AtomicU8,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

type Start = unsafe extern "C" fn(*mut bindings::cpufreq_policy) -> i32;
type Stop = unsafe extern "C" fn(*mut bindings::cpufreq_policy);

/// The callbacks invoked by the CPUFreq core under policy lifecycle serialization.
pub struct Callbacks {
    /// Allocates and attaches the governor state.
    pub init: Start,
    /// Detaches and frees the governor state.
    pub exit: Stop,
    /// Installs the policy's update hooks.
    pub start: Start,
    /// Removes and drains the policy's update hooks.
    pub stop: Stop,
    /// Applies new policy limits.
    pub limits: Stop,
}

/// A kernel governor descriptor at a permanent address.
pub struct Registration {
    raw: UnsafeCell<bindings::cpufreq_governor>,
    state: AtomicU8,
}

// SAFETY: One registrant initializes the descriptor; the CPUFreq core serializes list changes.
unsafe impl Sync for Registration {}

impl Registration {
    /// Declares a governor with a fixed name, flags and callbacks.
    #[inline(always)]
    pub const fn new(name: &'static CStr, flags: u8, callbacks: Callbacks) -> Self {
        // SAFETY: All fields of the C descriptor admit zero, including nullable callbacks.
        let mut raw = unsafe { MaybeUninit::<bindings::cpufreq_governor>::zeroed().assume_init() };
        let name = name.to_bytes_with_nul();
        assert!(name.len() <= raw.name.len());
        let mut index = 0;
        while index < name.len() {
            raw.name[index] = name[index] as _;
            index += 1;
        }
        raw.flags = flags;
        raw.init = Some(callbacks.init);
        raw.exit = Some(callbacks.exit);
        raw.start = Some(callbacks.start);
        raw.stop = Some(callbacks.stop);
        raw.limits = Some(callbacks.limits);
        Self {
            raw: UnsafeCell::new(raw),
            state: AtomicU8::new(0),
        }
    }

    /// Registers the descriptor with the caller's module owner, or NULL for builtins.
    ///
    /// # Safety
    /// The owner must be `THIS_MODULE` for the callbacks and static descriptor. The callbacks
    /// must fulfill the CPUFreq lifecycle contract. A module must unregister before unload.
    #[inline]
    pub unsafe fn register(&'static self, owner: *mut bindings::module) -> Result {
        if self
            .state
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
            .is_err()
        {
            return Err(EBUSY);
        }
        // SAFETY: This call owns initialization, and the owner and callback contract are live.
        let result = unsafe {
            ptr::addr_of_mut!((*self.raw.get()).owner).write(owner);
            to_result(bindings::cpufreq_register_governor(self.raw.get()))
        };
        self.state
            .store(if result.is_ok() { 2 } else { 0 }, Ordering::Release);
        result
    }

    /// Unregisters a governor with no remaining attached policies.
    ///
    /// # Safety
    /// The caller must serialize module teardown and ensure no policy can attach or stay attached.
    /// Module unload must also respect the lifetime of any deferred sysfs kobject releases.
    #[inline]
    pub unsafe fn unregister(&'static self) {
        if self
            .state
            .compare_exchange(2, 1, Ordering::Acquire, Ordering::Acquire)
            .is_ok()
        {
            // SAFETY: The registration is live, and the caller has drained its users.
            unsafe { bindings::cpufreq_unregister_governor(self.raw.get()) };
            self.state.store(0, Ordering::Release);
        }
    }
}

/// Access to an attached policy, without taking the CPUFreq semaphore again.
#[derive(Clone, Copy)]
pub struct Policy<'a> {
    raw: NonNull<bindings::cpufreq_policy>,
    _lifetime: PhantomData<&'a bindings::cpufreq_policy>,
}

macro_rules! policy_field {
    ($(#[$doc:meta])+ $name:ident, $ty:ty, $atomic:ty, $offset:ident) => {
        $(#[$doc])+
        #[inline(always)]
        pub fn $name(self) -> $ty {
            // SAFETY: The policy borrow covers the documented lifecycle restriction and
            // the generated offset selects the naturally aligned field of matching width.
            unsafe { <$atomic>::from_ptr(self.field_ptr::<$ty>(bindings::$offset)) }
                .load(Ordering::Relaxed)
        }
    };
}

macro_rules! frequency_field {
    ($(#[$doc:meta])+ $name:ident, $offset:ident) => {
        $(#[$doc])+
        #[inline(always)]
        pub fn $name(self) -> u32 {
            // SAFETY: The live policy and generated offset provide an aligned scalar. The
            // documented C writer and reader protocol allows one non-tearing sample with no
            // freshness guarantee, as with the governor's original scalar load.
            unsafe { read_once::read_u32::<{ bindings::$offset as usize }>(self.as_raw().cast()) }
        }
    };
}

impl<'a> Policy<'a> {
    /// Borrows a policy for a governor callback or an already synchronized scheduler update.
    ///
    /// # Safety
    /// The policy, masks and frequency table must remain live. The caller must serialize
    /// driver operations as required by CPUFreq and exclude changes to the active mask
    /// and lifecycle-only fields while using them.
    #[inline(always)]
    pub unsafe fn from_raw(raw: NonNull<bindings::cpufreq_policy>) -> Self {
        Self {
            raw,
            _lifetime: PhantomData,
        }
    }

    /// The policy pointer passed to other parts of the same C governor.
    #[inline(always)]
    pub fn as_raw(self) -> *mut bindings::cpufreq_policy {
        self.raw.as_ptr()
    }

    #[inline(always)]
    unsafe fn field_ptr<T>(self, offset: bindings::lunar_cpufreq_policy_field) -> *mut T {
        // SAFETY: Each caller uses the generated offset and matching C field type in its policy.
        unsafe { self.as_raw().cast::<u8>().add(offset as usize).cast() }
    }

    policy_field!(
        /// Managing CPU. CPUFreq establishes it before governor init and changes it under
        /// `policy->rwsem`, with the governor stopped, during CPU hotplug.
        cpu,
        u32,
        AtomicU32,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_CPU
    );

    frequency_field!(
        /// Current frequency. CPUFreq serializes slow transitions through its transition
        /// protocol, which does not hold the governor's scheduler update lock. Like the
        /// original C plain load, this can observe either frequency while one runs.
        current,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_CURRENT
    );

    frequency_field!(
        /// Policy minimum. CPUFreq sets and resolves it under `policy->rwsem`. A
        /// software boost table refresh can also assign it under CPU hotplug protection.
        /// As in the original C adaptive setter, a lockless reader can see an old or
        /// intermediate limit independently of the maximum.
        min,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_MIN
    );

    frequency_field!(
        /// Policy maximum. CPUFreq sets and resolves it under `policy->rwsem`, and a
        /// software boost table refresh can raise it. As with the C load, a lockless
        /// caller can see an old or intermediate value.
        max,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_MAX
    );

    frequency_field!(
        /// Hardware maximum. Drivers initialize it and a software boost table refresh
        /// can raise it while the policy is active. Like C, this sample does not take
        /// the boost writer's hotplug protection and can still observe the old maximum.
        hardware_max,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_HARDWARE_MAX
    );

    policy_field!(
        /// Driver support for fast switch, set at policy initialization before start.
        fast_switch_possible,
        bool,
        AtomicBool,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_FAST_POSSIBLE
    );

    policy_field!(
        /// CPUFreq enables/disables fast switch in governor lifecycle callbacks under
        /// `policy->rwsem`, outside the interval in which scheduler update hooks are live.
        fast_switch_enabled,
        bool,
        AtomicBool,
        lunar_cpufreq_policy_field_LUNAR_CPUFREQ_FAST_ENABLED
    );

    /// Active CPUs. The caller's lifecycle protection excludes changes to this mask.
    #[inline(always)]
    pub fn cpus(self) -> CpuMaskRef<'a> {
        // SAFETY: The active mask is live and stable for the callback's scope.
        unsafe {
            CpuMaskRef::from_raw(self.mask(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_CPUS))
        }
    }

    /// CPUs related to the policy, including offline siblings.
    #[inline(always)]
    pub fn related_cpus(self) -> CpuMaskRef<'a> {
        // SAFETY: The related mask is live and stable for the callback's scope.
        unsafe { CpuMaskRef::from_raw(self.related_mask()) }
    }

    /// The related mask as an argument to other kernel APIs.
    #[inline(always)]
    pub fn related_mask(self) -> *const bindings::cpumask {
        // SAFETY: The policy remains live and its related-mask pointer is initialized.
        unsafe { self.mask(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_RELATED) }
    }

    #[inline(always)]
    unsafe fn mask(self, offset: bindings::lunar_cpufreq_policy_field) -> *const bindings::cpumask {
        // SAFETY: The caller supplies a generated offset to a live cpumask_var_t field.
        unsafe {
            #[cfg(CONFIG_CPUMASK_OFFSTACK)]
            return self.field_ptr::<*mut bindings::cpumask>(offset).read();
            #[cfg(not(CONFIG_CPUMASK_OFFSTACK))]
            self.field_ptr::<bindings::cpumask>(offset)
        }
    }

    /// Reads the opaque payload installed by the owning governor.
    #[inline(always)]
    pub fn data(self) -> *mut c_void {
        // SAFETY: Callback serialization pins the payload owner.
        unsafe {
            self.field_ptr::<*mut c_void>(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_DATA)
                .read_volatile()
        }
    }

    /// Updates the owning governor's payload during init or exit.
    ///
    /// # Safety
    /// All readers must be excluded while replacing the pointer and the new payload must
    /// remain valid until removal.
    #[inline]
    pub unsafe fn set_data(self, data: *mut c_void) {
        // SAFETY: The caller owns the payload lifecycle under CPUFreq serialization.
        unsafe {
            self.field_ptr::<*mut c_void>(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_DATA)
                .write(data)
        };
    }

    /// Asks the core to enable fast switching during governor init.
    #[inline]
    pub fn enable_fast_switch(self) {
        // SAFETY: The governor holds the policy lifecycle lock.
        unsafe { bindings::cpufreq_enable_fast_switch(self.as_raw()) };
    }

    /// Disables fast switching during governor exit.
    #[inline]
    pub fn disable_fast_switch(self) {
        // SAFETY: The governor holds the policy lifecycle lock and has drained callbacks.
        unsafe { bindings::cpufreq_disable_fast_switch(self.as_raw()) };
    }

    /// Discards use of optional efficient-frequency hints.
    #[inline]
    pub fn clear_efficiencies(self) {
        // SAFETY: The policy is live and the caller serializes governor operations.
        unsafe {
            self.field_ptr::<bool>(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_EFFICIENCIES)
                .write(false)
        };
    }

    /// Selects the first raw frequency table entry and resets the cached table index.
    #[inline(always)]
    pub fn select_first_frequency(self) -> Option<u32> {
        // SAFETY: A non-NULL policy frequency table has at least the terminator entry.
        unsafe {
            let slot = self.field_ptr::<*mut bindings::cpufreq_frequency_table>(
                bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_TABLE,
            );
            let table = NonNull::new(slot.read())?;
            self.field_ptr::<u32>(bindings::lunar_cpufreq_policy_field_LUNAR_CPUFREQ_RESOLVED)
                .write(0);
            Some(ptr::addr_of!((*table.as_ptr()).frequency).read())
        }
    }

    /// Resolves a raw request against the table and policy limits without sleeping.
    #[inline(always)]
    pub fn resolve(self, frequency: u32) -> u32 {
        // SAFETY: The governor serializes access to CPUFreq's resolution cache.
        unsafe { bindings::cpufreq_driver_resolve_freq(self.as_raw(), frequency) }
    }

    /// Issues a fast frequency switch. Call with the governor update lock held.
    #[inline(always)]
    pub fn fast_switch(self, frequency: u32) {
        // SAFETY: The live policy is already serialized by the caller's update lock.
        unsafe { bindings::cpufreq_driver_fast_switch(self.as_raw(), frequency) };
    }

    /// Issues a slow request using `CPUFREQ_RELATION_L`, in worker context.
    #[inline]
    pub fn target_at_least(self, frequency: u32) {
        // SAFETY: The live policy's slow driver calls are serialized by the governor.
        unsafe { bindings::__cpufreq_driver_target(self.as_raw(), frequency, 0) };
    }

    /// Applies new limits with the slow-path work mutex held.
    #[inline]
    pub fn apply_limits(self) {
        // SAFETY: The governor serializes this with the slow target operation. This is the
        // inline cpufreq_policy_apply_limits() implementation in both supported branches.
        unsafe {
            let current = self.current();
            if self.max() < current {
                bindings::__cpufreq_driver_target(
                    self.as_raw(),
                    self.max(),
                    bindings::lunar_cpufreq_relation_LUNAR_CPUFREQ_RELATION_HE,
                );
            } else if self.min() > current {
                bindings::__cpufreq_driver_target(
                    self.as_raw(),
                    self.min(),
                    bindings::lunar_cpufreq_relation_LUNAR_CPUFREQ_RELATION_LE,
                );
            }
        }
    }
}

#[path = "governor_sysfs.rs"]
pub mod sysfs;

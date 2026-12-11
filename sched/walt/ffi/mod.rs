// SPDX-License-Identifier: GPL-2.0-only

//! WALT's private C state and resident debugfs registration entry.
#![allow(unsafe_code)]

use core::{
    mem::{
        align_of,
        offset_of,
        size_of, //
    },
    ptr::{
        addr_of,
        addr_of_mut, //
    }, //
};

use lunar::Perm;

use lunar::cpu::{
    CpuMaskRef,
    PossibleCpu, //
};

use lunar::{
    debugfs::ResidentDir,
    module_param::Scalar, //
};

pub(super) use lunar::debugfs::{
    ReadAt,
    ReadBytes, //
};

use generated::*;

pub(crate) mod avg;
pub(crate) mod boost;
pub(crate) mod cfs;
pub(crate) mod config;
pub(crate) mod core_ctl;
pub(crate) mod cycle_counter;
pub(crate) mod cycles;
pub(crate) mod fixup;
pub(super) mod governor;
pub(crate) mod halt;
pub(crate) mod input_boost;
pub(crate) mod lb;
pub(crate) mod midpoint;
pub(crate) mod mvp;
pub(crate) mod policy;
pub(crate) mod rt;
pub(crate) mod smart_freq;
pub(crate) mod sysctl;
pub(crate) mod tp;

mod generated {
    #![expect(
        dead_code,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        reason = "bindgen output keeps the C names and declares more than WALT uses"
    )]
    #![cfg_attr(
        not(CONFIG_REF_TRACKER),
        expect(
            improper_ctypes,
            reason = "without CONFIG_REF_TRACKER, task_struct holds an empty ref_tracker_dir"
        )
    )]
    #![cfg_attr(
        not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS),
        expect(
            unsafe_op_in_unsafe_fn,
            reason = "the bindings generated without the OEM hooks hold unsafe functions that use unsafe operations without an unsafe block"
        )
    )]

    use lunar::bindings::*;
    use lunar::bindings::{
        gov_attr_set,
        irq_work, //
    };

    type rq = lunar::ffi::c_void;
    type freq_constraints = lunar::ffi::c_void;
    type keytask_ctrl = lunar::ffi::c_void;
    type sa_task_struct = lunar::ffi::c_void;

    include!("ffi_bindings.rs");
}

const _: () = {
    assert!(size_of::<walt_sched_cluster>() == 0x208);
    assert!(align_of::<walt_sched_cluster>() == 8);
    assert!(offset_of!(walt_sched_cluster, smart_freq_info) == 0x1e0);
    assert!(size_of::<smart_freq_cluster_info>() == 0x1a0);
    assert!(align_of::<smart_freq_cluster_info>() == 8);
    assert!(offset_of!(smart_freq_cluster_info, cluster_active_reason) == 4);
};

#[cfg(MODULE)]
pub(super) static THIS_MODULE: lunar::ThisModule = {
    // `addr_of!` cast to `*mut`: rustc before 1.83 (the 6.12 toolchain) refuses
    // `addr_of_mut!` in a static. bindgen declares `__this_module` as `static mut`
    // and no reference is made, so the loader and C may still write through it.
    // SAFETY: The loader keeps this module object alive as long as WALT is loaded.
    unsafe { lunar::ThisModule::from_ptr(addr_of!(generated::__this_module).cast_mut()) }
};

#[cfg(not(MODULE))]
pub(super) static THIS_MODULE: lunar::ThisModule = {
    // SAFETY: Built-in WALT has no module object.
    unsafe { lunar::ThisModule::from_ptr(core::ptr::null_mut()) }
};

#[no_mangle]
static mut debugfs_walt_features: u32 = 0;

pub(crate) fn possible_cpus() -> impl Iterator<Item = PossibleCpu> {
    CpuMaskRef::possible().iter().map(|cpu| {
        // SAFETY: The index comes from the possible mask itself.
        unsafe { PossibleCpu::new_unchecked(cpu) }
    })
}

/// # Safety
/// `slot` must point to live, aligned C storage of the corresponding scalar type.
unsafe fn read_scalar<T: Scalar>(slot: *const T) -> T {
    // SAFETY: The caller supplies correctly typed, live C scalar storage.
    unsafe { T::read(slot) }
}

pub(super) fn yield_total() -> u32 {
    // SAFETY: The C counter is a permanent, aligned unsigned int sampled by one scalar load.
    unsafe { read_scalar(addr_of!(walt_sched_yield_counter)) }
}

pub(super) fn yields_to_sleep() -> impl Iterator<Item = u32> {
    (0..WALT_NR_CPUS).map(fixup::yield_to_sleep)
}

pub(super) fn active_reasons() -> impl Iterator<Item = u32> {
    // SAFETY: WALT publishes the cluster count and all cluster pointers before registration.
    let count = unsafe { read_scalar(addr_of!(num_sched_clusters)) }.clamp(0, WALT_NR_CPUS as i32);
    (0..count as usize).map(|index| {
        // SAFETY: The index is within sched_cluster. WALT's initialized topology and
        // smart_freq_info pointers remain live. The mutable reason is sampled by one scalar load.
        unsafe {
            let slot = addr_of!(sched_cluster).cast::<*mut walt_sched_cluster>();
            let cluster = slot.add(index).read();
            let info = addr_of!((*cluster).smart_freq_info).read();
            read_scalar(addr_of!((*info).cluster_active_reason))
        }
    })
}

/// Installs the files after the C WALT initialization has published its topology.
///
/// # Safety
/// Only WALT's one-shot work item may call this, after initializing smart-frequency state.
#[lunar::c_fn(walt_register_debugfs)]
pub(crate) unsafe fn walt_register_debugfs_rust() {
    let directory = ResidentDir::new(c"walt", None);
    // SAFETY: WALT is permanent after initialization. Its u32 and both vtables outlive the
    // files, and C and debugfs use scalar accesses to the feature bits without Rust references.
    unsafe {
        directory.create_u32(
            c"walt_features",
            Perm::DEFAULT,
            addr_of_mut!(debugfs_walt_features),
        );
        directory.read_only::<super::Counters>(c"debug_counters", Perm::READ_ONLY);
        directory.read_only::<super::SmartFreqStatus>(c"smart_freq_status", Perm::READ_ONLY);
    }
}

// SPDX-License-Identifier: GPL-2.0-only

//! WALT's private C state and resident debugfs registration entry.
#![allow(unsafe_code)]

pub(crate) mod avg;
pub(crate) mod core_ctl;
pub(crate) mod cycles;
pub(crate) mod fixup;
pub(super) mod governor;
pub(crate) mod midpoint;
pub(crate) mod sysctl;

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
use kernel::c_str;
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
        not(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS),
        expect(
            unsafe_op_in_unsafe_fn,
            reason = "the bindings generated without the OEM hooks hold unsafe functions that use unsafe operations without an unsafe block"
        )
    )]

    use kernel::bindings::*;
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

use generated::*;

pub(crate) fn possible_cpus() -> impl Iterator<Item = PossibleCpu> {
    CpuMaskRef::possible().iter().map(|cpu| {
        // SAFETY: The index comes from the possible mask itself.
        unsafe { PossibleCpu::new_unchecked(cpu) }
    })
}

const _: () = {
    assert!(size_of::<walt_sched_cluster>() == 0x208);
    assert!(align_of::<walt_sched_cluster>() == 8);
    assert!(offset_of!(walt_sched_cluster, smart_freq_info) == 0x1e0);
    assert!(size_of::<smart_freq_cluster_info>() == 0x1a0);
    assert!(align_of::<smart_freq_cluster_info>() == 8);
    assert!(offset_of!(smart_freq_cluster_info, cluster_active_reason) == 4);
};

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

#[no_mangle]
static mut debugfs_walt_features: u32 = 0;

/// Installs the files after the C WALT initialization has published its topology.
///
/// # Safety
/// Only WALT's one-shot work item may call this, after initializing smart-frequency state.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_register_debugfs_rust() {
    let directory = ResidentDir::new(c_str!("walt"), None);
    // SAFETY: WALT is permanent after initialization. Its u32 and both vtables outlive the
    // files, and C and debugfs use scalar accesses to the feature bits without Rust references.
    unsafe {
        directory.create_u32(
            c_str!("walt_features"),
            0o644,
            addr_of_mut!(debugfs_walt_features),
        );
        directory.read_only::<super::Counters>(c_str!("debug_counters"), 0o444);
        directory.read_only::<super::SmartFreqStatus>(c_str!("smart_freq_status"), 0o444);
    }
}

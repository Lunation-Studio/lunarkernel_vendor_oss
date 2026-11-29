// SPDX-License-Identifier: GPL-2.0-only

//! The calls into mpam_arch: its ready flag and its two PARTID exports.

#![allow(unsafe_code)]

use core::sync::atomic::{
    AtomicI32,
    Ordering, //
};
use lunar::{
    bindings::task_struct,
    prelude::*,
    task::Task, //
};

#[allow(
    improper_ctypes,
    reason = "pointer-only declarations; whether the lint fires depends on the task layout"
)]
extern "C" {
    static mut mpam_arch_initd: c_int;
    fn mpam_set_task_partid(task: *mut task_struct, partid: c_uint);
    fn mpam_sync_task(task: *mut task_struct);
}

/// Whether mpam_arch has its CPU limit, transport and sysfs ready (C
/// `smp_load_acquire(&mpam_arch_initd)`).
pub(crate) fn arch_initialized() -> bool {
    // SAFETY: mpam_arch defines and exports the int, which stays for as long as this module that
    // imports it; mpam_arch stores it with release ordering.
    let initd = unsafe { AtomicI32::from_ptr(core::ptr::addr_of_mut!(mpam_arch_initd)) };
    initd.load(Ordering::Acquire) != 0
}

/// Sets the task's PARTID and applies it where the task runs (`mpam_set_task_partid()`).
pub(crate) fn set_task_partid(task: &Task, partid: u32) {
    arch(task, Some(partid));
}

/// Applies the task's PARTID to this CPU (`mpam_sync_task()`).
pub(crate) fn sync_task(task: &Task) {
    arch(task, None);
}

fn arch(task: &Task, partid: Option<u32>) {
    let task = task.as_ptr();
    // SAFETY: both mpam_arch exports take a task that the caller's borrow keeps allocated for
    // the call, and accept any PARTID.
    unsafe {
        match partid {
            Some(partid) => mpam_set_task_partid(task, partid),
            None => mpam_sync_task(task),
        }
    }
}

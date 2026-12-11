// SPDX-License-Identifier: GPL-2.0
//! Private callback table; no registration modifies the cgroup subsystem.
#![allow(unsafe_code)]

use core::ptr;
use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::bindings;

#[no_mangle]
static oem_cgroup_hook: [AtomicU64; 33] = [const { AtomicU64::new(0) }; 33];

pub(crate) fn prepare() {
    oem_cgroup_hook[10].store(millet_can_attach as *const () as u64, Ordering::Release);
}

/// # Safety
/// A non-null taskset must be valid for exclusive iteration during cgroup migration.
#[no_mangle]
unsafe extern "C" fn millet_can_attach(set: *mut bindings::cgroup_taskset) -> i32 {
    if set.is_null() {
        return 0;
    }
    let current = lunar::task::current().as_ptr();
    // SAFETY: only current changes its subjective credentials, which are immutable once published.
    let euid = unsafe { (*ptr::addr_of!((*current).cred).read_volatile()).euid.val };
    let mut css = ptr::null_mut();
    // SAFETY: the C callback contract retains the migrating set and its tasks under cgroup_mutex.
    unsafe {
        let mut task = bindings::cgroup_taskset_first(set, &mut css);
        while !task.is_null() {
            let read = lunar::sync::rcu::read_lock();
            let _ = ptr::addr_of!((*task).real_cred).read_volatile();
            drop(read);
            if task != current && euid != 1000 && !bindings::capable(21) {
                lunar::pr_err!("Permission problem\n");
                return 1;
            }
            task = bindings::cgroup_taskset_next(set, &mut css);
        }
    }
    0
}

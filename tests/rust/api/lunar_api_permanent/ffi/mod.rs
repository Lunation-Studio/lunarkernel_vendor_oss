// SPDX-License-Identifier: GPL-2.0
//! The permanent hooks. The handlers take the argument types of the hook table and ignore
//! the objects.

use core::sync::atomic::Ordering;

use lunar::{
    binder::{
        Proc,
        ProcList, //
    },
    bindings as b, //
};

use super::Hits;

/// `android_vh_rwsem_read_wait_start(struct rw_semaphore *sem)`.
#[lunar::hook(android_vh_rwsem_read_wait_start, permanent)]
pub(super) fn rwsem_read_wait_start(data: &Hits, _sem: *mut b::rw_semaphore) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

/// `android_vh_binder_preset(struct hlist_head *hhead, struct mutex *lock,
/// struct binder_proc *proc)`, with the list and the process as `lunar::binder` views.
#[lunar::hook(android_vh_binder_preset, symbol = lunar_api_preset, permanent)]
pub(super) fn binder_preset(data: &Hits, _list: Option<ProcList>, _proc: &Proc) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

lunar::branch! {
    android16_6_12 => {
        pub(super) use record_rwsem_lock_starttime as rwsem_release;

        /// `android_vh_record_rwsem_lock_starttime(struct rw_semaphore *sem,
        /// unsigned long settime_jiffies)`.
        #[lunar::hook(android_vh_record_rwsem_lock_starttime, permanent)]
        pub(super) fn record_rwsem_lock_starttime(
            data: &Hits,
            _sem: *mut b::rw_semaphore,
            _jiffies: lunar::ffi::c_ulong,
        ) {
            data.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    android17_6_18 => {
        pub(super) use rwsem_lock_released as rwsem_release;

        /// `android_vh_rwsem_lock_released(struct rw_semaphore *sem)`.
        #[lunar::hook(android_vh_rwsem_lock_released, permanent)]
        pub(super) fn rwsem_lock_released(data: &Hits, _sem: *mut b::rw_semaphore) {
            data.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

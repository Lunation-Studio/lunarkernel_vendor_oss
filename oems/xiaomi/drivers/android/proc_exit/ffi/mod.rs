// SPDX-License-Identifier: GPL-2.0-only

//! Typed registration for the ACK mmput hook.

#![allow(unsafe_code)]

use core::ptr;
use lunar::{
    bindings,
    prelude::*,
    vendor_hook::Registration, //
};

/// Registration data of the hook; the probe ignores it.
pub(crate) struct Data;

static DATA: Data = Data;

lunar::vendor_hook! {
    /// Adjusts the niceness of a task that drops its mm while its group exits.
    struct Mmput: android_vh_mmput as proc_exit_mmput(
        _data: &Data, _mm: *mut bindings::mm_struct,
    ) => on_mmput;
}

fn on_mmput(_data: &Data, _mm: *mut bindings::mm_struct) {
    let current = lunar::task::current();
    let task = current.as_ptr();
    let mut comm = [0u8; 16];
    // SAFETY: current and its group leader stay live while current runs. Like the stock
    // module, the comm bytes and flags are sampled with single volatile loads and no task_lock.
    let (exiting, old_nice) = unsafe {
        let leader = (*task).group_leader;
        let old_nice = (*task).static_prio.wrapping_sub(120);
        if leader.is_null() {
            return;
        }
        let name = ptr::addr_of!((*leader).comm).cast::<u8>();
        for (index, byte) in comm.iter_mut().enumerate() {
            *byte = ptr::read_volatile(name.add(index));
        }
        let flags = ptr::read_volatile(ptr::addr_of!((*leader).flags));
        (flags & bindings::PF_EXITING != 0, old_nice)
    };
    let new_nice = crate::exit_nice(exiting, old_nice, &comm);
    if new_nice != old_nice {
        current.set_user_nice(new_nice);
    }
}

/// Owns the hook; dropping it unregisters the probe and waits for running callbacks.
pub(crate) struct Hook {
    _registration: Registration<Mmput>,
}

impl Hook {
    pub(crate) fn register() -> Result<Self> {
        Ok(Self {
            _registration: Registration::new_static(&DATA)?,
        })
    }
}

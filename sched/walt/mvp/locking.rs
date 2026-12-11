// SPDX-License-Identifier: GPL-2.0-only

//! Queues the mutex waiter of an MVP task ahead of the first waiter that is not one.
#![deny(unsafe_code)]

use crate::ffi::mvp::locking::{
    self as waiters,
    ListAdd, //
};

/// The `android_vh_alter_mutex_list_add` hook, under the lock's wait_lock with IRQs off.
pub(crate) fn list_add(add: ListAdd<'_>) {
    if waiters::disabled() {
        return;
    }

    let Some(add) = add.checked() else {
        return;
    };

    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    add.oem_waiter();
    if add.already_on_list() {
        return;
    }

    if !waiters::current_is_mvp() {
        return;
    }

    let mut pos = add.first();
    while let Some(waiter) = pos {
        let next = add.next(&waiter);
        if !waiter.is_mvp() {
            add.insert_before(waiter);
            return;
        }
        pos = next;
    }
}

pub(crate) fn init() {
    waiters::register();
}

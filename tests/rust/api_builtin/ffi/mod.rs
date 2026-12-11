// SPDX-License-Identifier: GPL-2.0
//! The permanent rwsem hook; the semaphore stays a raw pointer that the handler ignores.

use core::sync::atomic::Ordering;

use super::Hits;

/// `android_vh_rwsem_read_wait_start(struct rw_semaphore *sem)`.
#[lunar::hook(android_vh_rwsem_read_wait_start, symbol = lunar_api_builtin_wait, permanent)]
pub(super) fn rwsem_read_wait_start(data: &Hits, _sem: *mut lunar::bindings::rw_semaphore) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

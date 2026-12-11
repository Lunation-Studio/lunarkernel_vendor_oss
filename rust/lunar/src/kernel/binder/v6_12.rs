// SPDX-License-Identifier: GPL-2.0

//! r73 keeps `need_reply:1` in `binder_transaction`'s bitfield.

use crate::{
    binder::bits,
    bindings, //
};

/// `t->need_reply`.
///
/// # Safety
/// `t` points to a live transaction.
#[inline(always)]
pub(crate) unsafe fn need_reply(t: *mut bindings::binder_transaction) -> bool {
    // SAFETY: the caller keeps the transaction allocated, and zero is a valid
    // binder_transaction.
    let copy = unsafe { bits!(t, _bitfield_1) };
    copy.need_reply() != 0
}

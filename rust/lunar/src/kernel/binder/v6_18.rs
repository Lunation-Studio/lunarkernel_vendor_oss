// SPDX-License-Identifier: GPL-2.0

//! r75 replaced `need_reply:1` with `is_async:1` and `is_reply:1`, set when Binder allocates the
//! transaction (binder.c:3347).

use crate::{
    binder::bits,
    bindings, //
};

/// `!t->is_async && !t->is_reply`, the 6.12 meaning of `t->need_reply`.
///
/// # Safety
/// `t` points to a live transaction.
#[inline(always)]
pub(crate) unsafe fn need_reply(t: *mut bindings::binder_transaction) -> bool {
    // SAFETY: the caller keeps the transaction allocated, and zero is a valid
    // binder_transaction.
    let copy = unsafe { bits!(t, _bitfield_1) };
    copy.is_async() == 0 && copy.is_reply() == 0
}

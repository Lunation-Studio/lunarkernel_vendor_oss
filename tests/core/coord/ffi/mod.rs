// SPDX-License-Identifier: GPL-2.0

//! The C halves of this object.

#![expect(
    unsafe_code,
    reason = "the only unsafe code of the fixture: calls into its own C halves"
)]

use lunar::error::{
    Error,
    Result, //
};

use generated::{
    lunar_coord_c_advance,
    lunar_coord_c_events,
    lunar_coord_c_init,
    lunar_coord_c_seed,
    lunar_coord_soft_add,
    lunar_coord_soft_bat,
    lunar_coord_soft_queries,
    lunar_coord_soft_usb,
    lunar_coord_soft_wls, //
};

mod generated {
    #![allow(
        dead_code,
        improper_ctypes,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        unused_imports,
        reason = "the bindings mirror the C declarations and vary with the kernel configuration"
    )]

    use lunar::bindings::*;

    include!("ffi_bindings.rs");
}

fn result(ret: i32) -> Result {
    if ret < 0 {
        Err(Error::from_errno(ret))
    } else {
        Ok(())
    }
}

pub(super) fn soft_add() -> Result {
    // SAFETY: an FFI call of this object's C half with no requirements.
    result(unsafe { lunar_coord_soft_add() })
}

pub(super) fn soft_usb(online: i32) {
    // SAFETY: as above.
    unsafe { lunar_coord_soft_usb(online) }
}

pub(super) fn soft_wls(cmd: i32) -> Result {
    // SAFETY: as above.
    result(unsafe { lunar_coord_soft_wls(cmd) })
}

pub(super) fn soft_bat(status: i32) {
    // SAFETY: as above.
    unsafe { lunar_coord_soft_bat(status) }
}

pub(super) fn soft_queries() -> u64 {
    // SAFETY: as above.
    unsafe { lunar_coord_soft_queries() }
}

pub(super) fn c_init() -> Result {
    // SAFETY: as above.
    result(unsafe { lunar_coord_c_init() })
}

pub(super) fn c_events() -> u64 {
    // SAFETY: as above.
    unsafe { lunar_coord_c_events() }
}

pub(super) fn c_seed(tid: i32, group: u32) -> Result {
    // SAFETY: as above.
    result(unsafe { lunar_coord_c_seed(tid, group) })
}

pub(super) fn c_advance(ms: u32) {
    // SAFETY: as above.
    unsafe { lunar_coord_c_advance(ms) }
}

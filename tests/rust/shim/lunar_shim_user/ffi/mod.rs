// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use crate::common::ffi::{
    lunar_shim_add,
    lunar_shim_apply,
    lunar_shim_read_int,
    lunar_shim_value, //
};

extern "C" fn twice(value: i32) -> i32 {
    value * 2
}

pub(super) fn exercise() -> (i32, i32, i32) {
    // SAFETY: module symbol dependencies keep lunar_shim loaded. The callback has the exact
    // C integer prototype; the variable is read using the sample's READ_ONCE export.
    unsafe {
        (
            lunar_shim_add(20, 22),
            lunar_shim_apply(Some(twice), 21),
            lunar_shim_read_int(core::ptr::addr_of!(lunar_shim_value)),
        )
    }
}

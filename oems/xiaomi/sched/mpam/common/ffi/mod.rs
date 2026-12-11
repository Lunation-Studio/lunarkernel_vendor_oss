// SPDX-License-Identifier: GPL-2.0-only

#![allow(unsafe_code)]
#![allow(
    dead_code,
    non_camel_case_types,
    non_upper_case_globals,
    unreachable_pub,
    reason = "bindgen output keeps the C names and declares every listed item"
)]

// The kernel typedefs that the generated prototypes name; bindgen generates no type here.
use lunar::bindings::{
    bool_,
    u8_, //
};

include!("ffi_bindings.rs");

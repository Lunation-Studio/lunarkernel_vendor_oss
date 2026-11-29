// SPDX-License-Identifier: GPL-2.0
#![expect(
    dead_code,
    non_camel_case_types,
    non_upper_case_globals,
    unreachable_pub,
    reason = "the Binder declarations keep the C names and cover more than millet uses"
)]

use lunar::bindings::*;
use lunar::ffi::c_void;

type binder_node = c_void;
type binder_context = c_void;
type binder_lru_page = c_void;

include!("ffi_bindings.rs");

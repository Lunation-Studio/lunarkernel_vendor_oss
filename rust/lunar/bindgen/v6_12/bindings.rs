// SPDX-License-Identifier: GPL-2.0

//! C bindings of the `lunar` crate.
//!
//! Everything from the `bindings` crate, plus the items that `lunar/rust/lunar/bindgen_allowlist`
//! adds and the `lunar_rust_helper_*` C helpers (under their C names). The added items refer to
//! the types of the `bindings` crate, so `lunar::bindings::device` and `kernel::bindings::device`
//! are the same type. The build fails when an added name already exists in `bindings`, because a
//! local item would silently shadow the glob import.
//!
//! Modules should use the abstractions instead of this module.

#![allow(
    clippy::all,
    missing_docs,
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case,
    improper_ctypes,
    unreachable_pub,
    unsafe_op_in_unsafe_fn,
    dead_code,
    reason = "the generated declarations vary by kernel config, and Clippy runs separately"
)]
#![allow(
    clippy::undocumented_unsafe_blocks,
    reason = "bindgen's generated unsafe blocks depend on the selected declarations"
)]

pub use ::bindings::*;

// The bindings crate keeps these private (rust/bindings/lib.rs), so the glob import above does
// not bring them; define them the same way.
type __kernel_size_t = usize;
type __kernel_ssize_t = isize;
type __kernel_ptrdiff_t = isize;

// Private C tag named by the per-device policy allocation callback.
#[repr(C)]
pub struct blkcg {
    _opaque: [u8; 0],
}

include!(concat!(
    env!("OBJTREE"),
    "/rust/lunar/bindings_generated.rs"
));

include!(concat!(
    env!("OBJTREE"),
    "/rust/lunar/bindings_helpers_generated.rs"
));

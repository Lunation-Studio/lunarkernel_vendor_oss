// SPDX-License-Identifier: GPL-2.0

//! Layout helpers for a feature's `ffi/` code only.
//!
//! Code outside `ffi/` uses the safe interfaces of this crate. The raw C bindings are
//! [`crate::bindings`]; their layouts follow the kernel tree they were generated from and are
//! not a stable interface.

pub use kernel::types::Opaque;

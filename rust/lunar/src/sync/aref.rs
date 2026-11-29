// SPDX-License-Identifier: GPL-2.0

//! Internal reference counting support.
//!
//! 6.18 has these in `kernel::sync::aref`; 6.12 has them in [`kernel::types`]. This module
//! re-exports them under the 6.18 path, so that `lunar::sync::aref::ARef` works on both.

pub use kernel::types::{
    ARef,
    AlwaysRefCounted, //
};

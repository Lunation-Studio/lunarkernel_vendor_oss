// SPDX-License-Identifier: GPL-2.0

//! Raw C bindings and layout helpers, for a feature's `ffi/` code only.
//!
//! Code outside `ffi/` uses the safe interfaces of this crate. Layouts in [`bindings`] follow
//! the kernel tree they were generated from; they are not a stable interface.

pub use crate::bindings;
pub use kernel::types::Opaque;

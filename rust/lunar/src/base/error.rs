// SPDX-License-Identifier: GPL-2.0

//! Kernel errors: [`Error`], [`Result`], the errno [`code`]s and the C return-value adapters.
//!
//! The same items on 6.12 and 6.18. Fallible lunar interfaces return [`Result`], so a
//! module handles errors with `?` and never writes a negative errno by hand:
//!
//! ```ignore
//! use lunar::error::{code::EINVAL, Result};
//!
//! fn check(level: u32) -> Result {
//!     if level > 3 {
//!         return Err(EINVAL);
//!     }
//!     Ok(())
//! }
//! ```
//!
//! [`to_result`] and [`from_err_ptr`] turn C return values into a [`Result`]; only `ffi/` code
//! that calls C directly needs them.

pub use kernel::error::{
    code,
    from_err_ptr,
    to_result,
    Error,
    Result, //
};

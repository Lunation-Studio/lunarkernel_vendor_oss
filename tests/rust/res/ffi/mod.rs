// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use lunar::ffi::c_void;

use lunar::prelude::*;

use generated::{
    lunar_res_soft_add,
    lunar_res_soft_del, //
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

    include!("ffi_bindings.rs");
}

/// The resources added by the C half.
pub(super) struct Soft(*mut c_void);

// SAFETY: the pointer is only handed back to `lunar_res_soft_del`, from any thread.
unsafe impl Send for Soft {}

// SAFETY: `Soft` has no methods that use the pointer through `&self`.
unsafe impl Sync for Soft {}

impl Soft {
    pub(super) fn add() -> Result<Self> {
        // SAFETY: an FFI call with no further requirements.
        let soft = unsafe { lunar_res_soft_add() };
        let soft = lunar::error::from_err_ptr(soft)?;
        Ok(Soft(soft))
    }
}

impl Drop for Soft {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_res_soft_add` and is deleted only here.
        unsafe { lunar_res_soft_del(self.0) };
    }
}

// SAFETY: `Clk` (r75's and lunar's) is a `struct clk *` and not `Send` only because raw pointers
// are not; the clk API may be called on it from any thread. `Regulator` is already `Send`.
unsafe impl Send for super::ResDriver {}

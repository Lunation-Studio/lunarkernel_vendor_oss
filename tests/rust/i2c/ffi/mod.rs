// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use core::sync::atomic::Ordering;

use lunar::ffi::c_void;

use lunar::prelude::*;

use super::ADAPTER_NR;

use generated::{
    lunar_i2c_soft_add,
    lunar_i2c_soft_del,
    lunar_i2c_soft_nr, //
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

/// The adapter and client added by the C half.
pub(super) struct Soft(*mut c_void);

// SAFETY: the pointer is only handed back to `lunar_i2c_soft_del`, from any thread.
unsafe impl Send for Soft {}

// SAFETY: `Soft` has no methods that use the pointer through `&self`.
unsafe impl Sync for Soft {}

impl Soft {
    pub(super) fn add() -> Result<Self> {
        // SAFETY: an FFI call with no further requirements.
        let soft = unsafe { lunar_i2c_soft_add() };
        let soft = lunar::error::from_err_ptr(soft)?;
        // SAFETY: `soft` is a valid pointer from `lunar_i2c_soft_add`.
        ADAPTER_NR.store(unsafe { lunar_i2c_soft_nr(soft) }, Ordering::Relaxed);
        Ok(Soft(soft))
    }
}

impl Drop for Soft {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_i2c_soft_add` and is deleted only here.
        unsafe { lunar_i2c_soft_del(self.0) };
    }
}

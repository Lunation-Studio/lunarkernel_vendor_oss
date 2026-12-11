// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use lunar::ffi::c_void;

use lunar::prelude::*;

use lunar::pwm::{
    self,
    Chip, //
};

use super::PwmData;

use generated::{
    lunar_pwm_soft_add,
    lunar_pwm_soft_del, //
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

/// The device added by the C half.
pub(super) struct Soft(*mut c_void);

// SAFETY: the pointer is only handed back to `lunar_pwm_soft_del`, from any thread.
unsafe impl Send for Soft {}

// SAFETY: `Soft` has no methods that use the pointer through `&self`.
unsafe impl Sync for Soft {}

impl Soft {
    pub(super) fn add() -> Result<Self> {
        // SAFETY: an FFI call with no further requirements.
        let soft = lunar::error::from_err_ptr(unsafe { lunar_pwm_soft_add() })?;
        Ok(Soft(soft))
    }
}

impl Drop for Soft {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_pwm_soft_add` and is deleted only here.
        unsafe { lunar_pwm_soft_del(self.0) };
    }
}

// The generic release adapter calls the C callback saved by pwmchip_alloc().
// Its branch must be covered and checked against the real vmlinux callee.
#[used]
#[link_section = ".rodata..lunar_external_indirect"]
static RELEASE_KCFI: pwm::ReleaseKcfiRecord = Chip::<PwmData>::release_kcfi_record();

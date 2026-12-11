// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use lunar::bindings::platform_device;

use lunar::prelude::*;

use generated::{
    lunar_platform_soft_add,
    lunar_platform_soft_del,
    lunar_platform_soft_kick, //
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

    use lunar::bindings::platform_device;

    include!("ffi_bindings.rs");
}

/// The software device added by the C half; removed when the fw_cfg device goes.
pub(super) struct SoftDevice(*mut platform_device);

// SAFETY: the pointer is only handed back to `lunar_platform_soft_del`, from any thread.
unsafe impl Send for SoftDevice {}

// SAFETY: `SoftDevice` has no methods that use the pointer through `&self`.
unsafe impl Sync for SoftDevice {}

impl Drop for SoftDevice {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_platform_soft_add` and is deleted only here.
        unsafe { lunar_platform_soft_del(self.0) };
    }
}

impl SoftDevice {
    pub(super) fn add() -> Result<Self> {
        // SAFETY: the C fixture registers and returns an owned platform device.
        lunar::error::from_err_ptr(unsafe { lunar_platform_soft_add() }).map(Self)
    }
}

pub(super) fn kick(irq: u32) -> i32 {
    // SAFETY: the caller holds the fixture's registration for this IRQ. The number is passed
    // by value and the kernel's irqchip accessor handles invalid numbers.
    unsafe { lunar_platform_soft_kick(irq) }
}

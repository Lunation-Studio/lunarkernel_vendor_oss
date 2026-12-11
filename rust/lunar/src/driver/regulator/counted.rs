// SPDX-License-Identifier: GPL-2.0

//! A regulator consumer that can own multiple native enable references.

use crate::{
    bindings,
    compat::device_raw,
    device::Device,
    prelude::*, //
};
use core::ptr::NonNull;
use kernel::{
    error::{
        from_err_ptr,
        to_result, //
    },
    sync::aref::ARef, //
};

/// An owned regulator with the native enable and disable semantics.
pub struct Consumer {
    raw: NonNull<bindings::regulator>,
    holds: i32,
    _dev: ARef<Device>,
}

// SAFETY: the regulator reference and its device reference are not task-local.
unsafe impl Send for Consumer {}

impl Consumer {
    /// Gets a regulator for this device and supply name.
    pub fn get(dev: &Device, supply: &CStr) -> Result<Self> {
        // SAFETY: the device and terminated supply name are retained through this lookup.
        let raw = from_err_ptr(unsafe {
            bindings::regulator_get(device_raw(dev), supply.as_ptr().cast())
        })?;
        Ok(Self {
            raw: NonNull::new(raw).ok_or(ENODEV)?,
            holds: 0,
            _dev: dev.into(),
        })
    }

    /// Takes one native enable reference, unless the consumer's count would overflow.
    pub fn enable(&mut self) -> Result {
        if self.holds == i32::MAX {
            return Err(EOVERFLOW);
        }
        // SAFETY: the consumer handle is live and its use count is serialized by &mut self.
        to_result(unsafe { bindings::regulator_enable(self.raw.as_ptr()) })?;
        self.holds += 1;
        Ok(())
    }

    /// Calls the native disable operation, which checks for an unbalanced disable.
    pub fn disable(&mut self) -> Result {
        // SAFETY: the handle is live; C rejects an unbalanced disable.
        to_result(unsafe { bindings::regulator_disable(self.raw.as_ptr()) })?;
        if self.holds > 0 {
            self.holds -= 1;
        }
        Ok(())
    }

    /// Tests whether the regulator reports a positive enable state.
    pub fn is_enabled(&self) -> bool {
        // SAFETY: the handle remains live for this operation.
        unsafe { bindings::regulator_is_enabled(self.raw.as_ptr()) > 0 }
    }

    /// Reads the voltage in microvolts, or returns the native error.
    pub fn voltage(&self) -> Result<i32> {
        // SAFETY: the handle remains live for this operation.
        let value = unsafe { bindings::regulator_get_voltage(self.raw.as_ptr()) };
        to_result(value)?;
        Ok(value)
    }

    /// Requests one exact voltage in microvolts.
    pub fn set_voltage(&mut self, value: i32) -> Result {
        // SAFETY: the live exclusive consumer may request a new voltage.
        to_result(unsafe { bindings::regulator_set_voltage(self.raw.as_ptr(), value, value) })
    }

    /// Sets a voltage range in microvolts. A zero minimum releases the lower bound.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn set_voltage_range(&mut self, min_uv: i32, max_uv: i32) -> Result {
        // SAFETY: this uniquely owned consumer is live; the core validates the bounds.
        to_result(unsafe { bindings::regulator_set_voltage(self.raw.as_ptr(), min_uv, max_uv) })
    }

    /// Changes this consumer's load vote in microamps. A vote of zero clears it.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn set_load(&mut self, microamps: u32) -> Result {
        let microamps = microamps.try_into().map_err(|_| EINVAL)?;
        // SAFETY: this uniquely owned consumer is live; the core applies votes under its lock.
        to_result(unsafe { bindings::regulator_set_load(self.raw.as_ptr(), microamps) })
    }

    /// Releases this consumer's enable references until all are gone or the first error occurs.
    fn disable_all(&mut self) {
        while self.holds > 0 && self.disable().is_ok() {}
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        self.disable_all();
        // SAFETY: balances the single counted regulator_get reference.
        unsafe { bindings::regulator_put(self.raw.as_ptr()) };
    }
}

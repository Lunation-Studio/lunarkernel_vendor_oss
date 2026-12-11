// SPDX-License-Identifier: GPL-2.0

//! Static system sleep callbacks for a native platform driver registration.

use crate::{
    bindings,
    device::Device,
    driver::RegistrationOps,
    platform,
    prelude::*, //
};
use core::marker::PhantomData;
use kernel::types::Opaque;

/// Optional sleep and resume callbacks, shared with hibernation freeze and restore.
pub trait SleepOps: platform::Driver + 'static {
    /// Runs on system suspend or freeze.
    fn suspend(dev: &Device) -> Result;

    /// Runs on system resume or restore.
    fn resume(dev: &Device) -> Result;
}

/// A native platform adapter with system sleep callbacks installed before registration.
pub struct Adapter<T>(PhantomData<T>);

impl<T: SleepOps> Adapter<T> {
    const OPS: bindings::dev_pm_ops = bindings::dev_pm_ops {
        suspend: Some(suspend::<T>),
        resume: Some(resume::<T>),
        freeze: Some(suspend::<T>),
        restore: Some(resume::<T>),
        // SAFETY: other fields are optional function pointers.
        ..unsafe { core::mem::zeroed() }
    };
}

// SAFETY: registration and unregistration use the native adapter on the same pinned object.
unsafe impl<T: SleepOps> RegistrationOps for Adapter<T> {
    type RegType = bindings::platform_driver;

    unsafe fn register(
        reg: &Opaque<Self::RegType>,
        name: &'static crate::compat::DriverName,
        module: &'static ThisModule,
    ) -> Result {
        // SAFETY: the native adapter preserves pm. The unregistered storage is exclusively
        // initialized here and the promoted vtable is immutable for the registration lifetime.
        unsafe {
            (*reg.get()).driver.pm = &Self::OPS;
            platform::Adapter::<T>::register(reg, name, module)
        }
    }

    unsafe fn unregister(reg: &Opaque<Self::RegType>) {
        // SAFETY: this is the matching successful native registration.
        unsafe { platform::Adapter::<T>::unregister(reg) };
    }
}

unsafe extern "C" fn suspend<T: SleepOps>(dev: *mut bindings::device) -> i32 {
    // SAFETY: driver core retains the device throughout the PM callback.
    T::suspend(unsafe { Device::from_raw(dev) }).map_or_else(Error::to_errno, |()| 0)
}

unsafe extern "C" fn resume<T: SleepOps>(dev: *mut bindings::device) -> i32 {
    // SAFETY: driver core retains the device throughout the PM callback.
    T::resume(unsafe { Device::from_raw(dev) }).map_or_else(Error::to_errno, |()| 0)
}

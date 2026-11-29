// SPDX-License-Identifier: GPL-2.0

//! Network device notifier chain registrations.

use super::Data;
use crate::ffi::{
    c_ulong,
    c_void, //
};
use crate::{
    bindings,
    netdev::Device, //
};
use core::ptr;
use kernel::{
    prelude::*,
    types::Opaque, //
};

/// Receiver of synchronous netdevice events, including registration replay.
pub trait Observer: Send + Sync {
    /// Handles a device event in the kernel notifier's locking context.
    fn event(&self, event: c_ulong, device: Device<'_>) -> i32;
}

/// Owns a slot in the global chain and the data used by that slot.
pub struct Registration<T: Observer>(KBox<Data<T>>);

// SAFETY: Moving the owner leaves its allocation in place. The chain serializes removal.
unsafe impl<T: Observer> Send for Registration<T> {}

// SAFETY: The callback shares only T, which is Sync. The kernel manages the opaque chain link.
unsafe impl<T: Observer> Sync for Registration<T> {}

impl<T: Observer> Registration<T> {
    /// Registers an observer. Call in process context with RTNL unheld.
    ///
    /// # Safety
    /// The owning module must drop the registration before unloading its callback code.
    pub unsafe fn new(data: T) -> Result<Self> {
        let entry = KBox::new(
            Data {
                nb: Opaque::uninit(),
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: The unpublished allocation is stable. The chain owns no pointer on failure.
        unsafe {
            entry.nb.get().write(bindings::notifier_block {
                notifier_call: Some(event::<T>),
                next: ptr::null_mut(),
                priority: 0,
            });
            kernel::error::to_result(bindings::register_netdevice_notifier(entry.nb.get()))?;
        }
        Ok(Self(entry))
    }
}

impl<T: Observer> Drop for Registration<T> {
    fn drop(&mut self) {
        // SAFETY: The kernel serializes notifier removal with all invocations of this entry.
        unsafe { bindings::unregister_netdevice_notifier(self.0.nb.get()) };
    }
}

unsafe extern "C" fn event<T: Observer>(
    nb: *mut bindings::notifier_block,
    event: c_ulong,
    info: *mut c_void,
) -> i32 {
    // SAFETY: nb is the first field of the retained repr(C) allocation. The chain passes a
    // notifier-info prefix and retains its device for the duration of the observer call.
    unsafe {
        let data = &(*nb.cast::<Data<T>>()).data;
        let device = Device::from_raw((*info.cast::<bindings::netdev_notifier_info>()).dev);
        data.event(event, device)
    }
}

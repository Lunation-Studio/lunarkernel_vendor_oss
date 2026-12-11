// SPDX-License-Identifier: GPL-2.0
//! Power-supply access borrowed strictly from a subsystem notifier invocation.
use crate::bindings;
use crate::ffi::c_void;
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    ptr::NonNull, //
};
use kernel::{
    prelude::*, //
};

/// A callback-local supply. A device reference alone does not retain its provider.
/// This token cannot be constructed by safe callers or retained beyond the callback.
/// It is neither Send nor Sync: all property calls finish on the notifying task.
pub struct Supply<'a> {
    raw: NonNull<c_void>,
    _callback: PhantomData<&'a mut ()>,
}

impl Supply<'_> {
    /// # Safety
    /// data is the supply passed by power_supply_changed_work to its blocking notifier.
    /// unregister cancels that work synchronously before freeing desc/driver data/code.
    /// The borrow must end before the notifier returns; get/put alone is insufficient.
    pub(crate) unsafe fn from_callback<'a>(data: *mut c_void) -> Option<Supply<'a>> {
        NonNull::new(data).map(|raw| Supply {
            raw,
            _callback: PhantomData,
        })
    }

    /// Tests the callback-local provider name without exposing its storage.
    pub fn named(&self, name: &CStr) -> bool {
        // SAFETY: notifier cancellation retains desc/name through this call; name is terminated.
        unsafe { bindings::supply_name_matches(self.raw.as_ptr(), name.as_ptr().cast()) }
    }

    /// Samples ONLINE synchronously while the notifying provider remains alive.
    pub fn online(&self) -> Result<i32> {
        let mut value = 0;
        // SAFETY: unregister cannot finish cancel_work_sync(changed_work) until this callback
        // returns. Thus desc/get_property/driver data remain live. If unregister already
        // decremented use_cnt, get_property returns ENODEV without calling the provider.
        // value is exclusive initialized storage and no provider pointer escapes this call.
        kernel::error::to_result(unsafe {
            bindings::supply_online(self.raw.as_ptr(), &mut value)
        })?;
        Ok(value)
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Typed reception callbacks, published and withdrawn under RTNL.

use super::{
    Device,
    Rtnl, //
};
use crate::{
    bindings,
    skb::{
        OwnedSkb,
        RxSkb, //
    }, //
};
use core::ptr::NonNull;
use kernel::{
    error::to_result,
    prelude::*, //
};

/// `rx_handler_result_t` with the native C enum identity for kCFI.
#[repr(transparent)]
#[cfi_encoding = "17rx_handler_result"]
pub struct RxResult(pub bindings::rx_handler_result_t);

impl RxResult {
    /// Provides the bindgen callback type while retaining the C enum's kCFI identity.
    pub const fn mode_callback<Data, Port>(
        func: unsafe extern "C" fn(*mut Data, *mut Port, *mut bindings::sk_buff) -> Self,
    ) -> Option<
        unsafe extern "C" fn(
            *mut Data,
            *mut Port,
            *mut bindings::sk_buff,
        ) -> bindings::rx_handler_result_t,
    > {
        // SAFETY: RxResult is ABI-transparent over the integer bindgen uses for the enum.
        Some(unsafe { core::mem::transmute(func) })
    }
}

/// Return paths that hand a modified or replaced skb back to the stack.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Continue {
    /// Continue on the skb's new device.
    Another,
    /// Continue with handlers registered for this exact device.
    Exact,
    /// Continue normal processing.
    Pass,
}

/// The handler's disposition for the stack's skb reference.
pub enum Outcome<'a> {
    /// Leave the original descriptor with the receive stack.
    Pass(RxSkb<'a>),
    /// Return ownership of the writable descriptor to the receive stack.
    Continue(Continue, OwnedSkb),
    /// The handler has freed or taken ownership of the packet.
    Consumed,
}

/// An RX handler and the C-compatible data installed with it.
pub trait Handler {
    /// Data retained by the registration until synchronous removal.
    type Data;

    /// Receives one packet in the kernel's network RCU read-side section.
    fn receive(data: NonNull<Self::Data>, skb: RxSkb<'_>) -> Outcome<'_>;
}

unsafe extern "C" fn receive<H: Handler>(pending: *mut *mut bindings::sk_buff) -> RxResult {
    // SAFETY: The receive core invokes the registered callback with an exclusive stack slot
    // in an RCU read-side section and ensures replacement data stays live throughout.
    unsafe {
        let skb = RxSkb::from_slot(pending);
        let data = bindings::netdev_rx_data(skb.view().device_ptr());
        let result = match NonNull::new(data.cast::<H::Data>()) {
            Some(data) => H::receive(data, skb),
            None => Outcome::Pass(skb),
        };
        RxResult(match result {
            Outcome::Consumed => bindings::rx_handler_result_RX_HANDLER_CONSUMED,
            Outcome::Pass(skb) => {
                skb.keep();
                bindings::rx_handler_result_RX_HANDLER_PASS
            }
            Outcome::Continue(result, skb) => {
                pending.write(skb.into_raw());
                match result {
                    Continue::Another => bindings::rx_handler_result_RX_HANDLER_ANOTHER,
                    Continue::Exact => bindings::rx_handler_result_RX_HANDLER_EXACT,
                    Continue::Pass => bindings::rx_handler_result_RX_HANDLER_PASS,
                }
            }
        })
    }
}

fn callback<H: Handler>() -> bindings::rx_handler_func_t {
    // SAFETY: RxResult is ABI-transparent. The callback retains Clang's native enum hash.
    Some(unsafe {
        core::mem::transmute::<
            unsafe extern "C" fn(*mut *mut bindings::sk_buff) -> RxResult,
            unsafe extern "C" fn(*mut *mut bindings::sk_buff) -> bindings::rx_handler_result_t,
        >(receive::<H>)
    })
}

/// Tests whether a lower device already has an RX handler under RTNL.
pub fn occupied(_rtnl: &Rtnl, dev: Device<'_>) -> bool {
    // SAFETY: RTNL protects the handler pointer and the device is retained by the borrow.
    unsafe { bindings::netdev_rx_matches(dev.as_ptr(), None) }
}

/// Installs a typed RX handler on a lower device under RTNL.
///
/// # Safety
/// The data and handler code must remain live until `unregister` finishes. Data can be accessed
/// on multiple CPUs concurrently and its owner must synchronize mutation. The owner retains
/// the lower device and removes the registration before freeing its data or unloading.
pub unsafe fn register<H: Handler>(
    _rtnl: &Rtnl,
    dev: Device<'_>,
    data: NonNull<H::Data>,
) -> Result {
    // SAFETY: RTNL serializes installation and the caller retains callback code and data.
    to_result(unsafe {
        bindings::netdev_rx_handler_register(dev.as_ptr(), callback::<H>(), data.as_ptr().cast())
    })
}

/// Looks up the data under RTNL if this exact handler is installed.
pub fn data<H: Handler>(_rtnl: &Rtnl, dev: Device<'_>) -> Option<NonNull<H::Data>> {
    // SAFETY: RTNL serializes mutation of both pointers. Only this handler stores H::Data.
    unsafe {
        bindings::netdev_rx_matches(dev.as_ptr(), callback::<H>())
            .then(|| NonNull::new(bindings::netdev_rx_data(dev.as_ptr()).cast()))
            .flatten()
    }
}

/// Withdraws this exact handler and returns its data after a network RCU grace period.
pub fn unregister<H: Handler>(rtnl: &Rtnl, dev: Device<'_>) -> Option<NonNull<H::Data>> {
    let data = data::<H>(rtnl, dev)?;
    // SAFETY: We still hold RTNL. The kernel drains the callbacks before clearing the data.
    unsafe { bindings::netdev_rx_handler_unregister(dev.as_ptr()) };
    Some(data)
}

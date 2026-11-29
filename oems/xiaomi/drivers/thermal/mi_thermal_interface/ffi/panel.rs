// SPDX-License-Identifier: GPL-2.0
//! Panel lookup and notifier registration and callback lifetimes.

use super::*;

/// Opaque identity: the audited stock panel notifier stores/compares this address only.
pub(crate) struct Panel(NonNull<bindings::drm_panel>);

// SAFETY: no allocation is accessed through this identity; moving it cannot dereference panel.
unsafe impl Send for Panel {}

impl Panel {
    /// Looks up the panel at an index in the device-tree node.
    pub(crate) fn at(node: &Node, index: i32) -> Result<Option<Self>> {
        let raw =
            // SAFETY: `node` owns an OF reference throughout the lookup. The helper initializes
            // its phandle arguments, releases the temporary node reference, and preserves error
            // pointers for `from_err_ptr`. The panel address is stored only as an opaque identity
            // for the notifier, which neither dereferences it nor requires a retained panel ref.
            kernel::error::from_err_ptr(unsafe { bindings::node_panel_at(node.as_ptr(), index) })?;
        Ok(NonNull::new(raw).map(Self))
    }

    /// Registers a notifier if both panel provider functions are available.
    #[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
    pub(crate) fn subscribe(&self) -> Result<Option<PanelRegistration>> {
        #[cfg(MODULE)]
        let lookup = (
            RawSymbol::get(c_str!("panel_event_notifier_register")),
            RawSymbol::get(c_str!("panel_event_notifier_unregister")),
        );
        #[cfg(not(MODULE))]
        let lookup = (providers::legacy(), providers::legacy());
        match lookup {
            (Some(register), Some(unregister)) => {
                panel_register(self.0.as_ptr(), register, unregister).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Registers the notifier with the provider that the HyperOS 3 module links, as client 15
    /// (`PANEL_EVENT_NOTIFIER_CLIENT_MM` of the soc-sm8850 provider; each slot takes one client).
    #[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
    pub(crate) fn subscribe(&self) -> Result<Option<PanelRegistration>> {
        // SAFETY: THIS_MODULE owns screen_event and its permanent static state.
        if !unsafe { bindings::try_module_get(crate::THIS_MODULE.as_ptr()) } {
            return Err(ENODEV);
        }
        // SAFETY: the bindgen prototype of the provider with the stock enum and callback
        // types; the provider treats panel as an identity and the callback data is unused.
        let cookie = unsafe {
            generated::panel_event_notifier_register(
                PanelTag(1),
                PanelClient(15),
                self.0.as_ptr(),
                panel_event,
                ptr::null_mut(),
            )
        };
        if let Err(error) = lunar::error::from_err_ptr(cookie) {
            // SAFETY: failure publishes no callback, so balance only this unsuccessful self-pin.
            unsafe { bindings::module_put(crate::THIS_MODULE.as_ptr()) };
            return Err(error);
        }
        Ok(Some(PanelRegistration { cookie }))
    }
}

// SAFETY: callback/code are permanently pinned and provider serializes unregister.
unsafe impl Send for PanelRegistration {}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_panel_register_call"]
/// Registers the panel callback with the provider.
pub(super) fn panel_register(
    panel: *mut bindings::drm_panel,
    register: PanelRegisterRef,
    unregister: PanelUnregisterRef,
) -> Result<PanelRegistration> {
    // SAFETY: THIS_MODULE owns screen_event and its permanent static state; NULL means builtin.
    if !unsafe { bindings::try_module_get(crate::THIS_MODULE.as_ptr()) } {
        return Err(ENODEV);
    }
    // SAFETY: exact stock enum/callback ABI (checked by indirect_call!); both providers
    // remain pinned. The provider treats panel as an identity and callback data is unused.
    let cookie = unsafe {
        #[cfg(MODULE)]
        let call: PanelRegister = core::mem::transmute(register.as_ptr());
        #[cfg(not(MODULE))]
        let call = register.function();
        call(
            PanelTag(1),
            PanelClient(6),
            panel,
            panel_event,
            ptr::null_mut(),
        )
    };
    if let Err(error) = kernel::error::from_err_ptr(cookie) {
        // SAFETY: failure publishes no callback, so balance only this unsuccessful self-pin.
        unsafe { bindings::module_put(crate::THIS_MODULE.as_ptr()) };
        return Err(error);
    }
    Ok(PanelRegistration {
        _register: register,
        unregister,
        cookie,
    })
}

impl Drop for PanelRegistration {
    fn drop(&mut self) {
        panel_unregister(self);
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_panel_unregister_call"]
/// Unregisters the panel callback from the provider.
pub(super) fn panel_unregister(registration: &mut PanelRegistration) {
    // SAFETY: cookie is exactly the successful result (including NULL) of this still-pinned
    // provider; subscriber code/statics remain pinned after return for already copied callbacks.
    unsafe {
        #[cfg(MODULE)]
        let call: unsafe extern "C" fn(*mut c_void) =
            core::mem::transmute(registration.unregister.as_ptr());
        #[cfg(not(MODULE))]
        let call = registration.unregister.function();
        call(registration.cookie);
    }
}

/// Unregisters the panel callback from the linked provider (HyperOS 3 form).
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
fn panel_unregister(registration: &mut PanelRegistration) {
    // SAFETY: cookie is exactly the successful result (including NULL) of the linked provider;
    // subscriber code/statics remain pinned after return for already copied callbacks.
    unsafe { generated::panel_event_notifier_unregister(registration.cookie) };
}

/// The provider calls this through kCFI. The C name lets every build compare its type word with
/// the stock one declared in `[abi] kcfi_typeid`.
///
/// # Safety
/// The provider passes a fully initialized callback-local notification, or NULL. Subscriber
/// code/statics were permanently pinned before publication; no provider pointer may escape.
#[export_name = "ti_panel_event"]
unsafe extern "C" fn panel_event(
    tag: PanelTag,
    notification: *mut panel_event_notification,
    _: *mut c_void,
) {
    if notification.is_null() {
        crate::screen_event(tag.0 as i32, false, 0, false);
        return;
    }
    // SAFETY: the audited provider retains this notification throughout this callback.
    let (event, early) = unsafe {
        (
            (*notification).notif_type as i32,
            (*notification).notif_data.early_trigger,
        )
    };
    crate::screen_event(tag.0 as i32, true, event, early);
}

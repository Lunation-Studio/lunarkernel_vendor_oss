// SPDX-License-Identifier: GPL-2.0
//! Panel lookup, the panel notifier ABI, notifier registration and callback lifetimes.

use super::*;

// SAFETY: the stock prototypes use these unsigned C enum identities; the gate compares
// the emitted indirect calls with this module's C ABI witnesses in build_abi.h.
lunar::__lunar_hook_enum! { unsafe;
    pub(super) struct PanelTag: u32, c_name: "panel_event_notifier_tag", encoding: "24panel_event_notifier_tag";
}

// SAFETY: same ABI requirement as PanelTag, with the distinct stock client enum tag.
lunar::__lunar_hook_enum! { unsafe;
    pub(super) struct PanelClient: u32, c_name: "panel_event_notifier_client", encoding: "27panel_event_notifier_client";
}

// Match the module-owned C declaration on every build as well.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
const _: () = {
    assert!(
        core::mem::size_of::<panel_event_notification>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_panel_event_notification
                as usize
    );
    assert!(
        core::mem::align_of::<panel_event_notification>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_panel_event_notification
                as usize
    );
    assert!(
        core::mem::size_of::<panel_event_notifier_data>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_panel_event_notifier_data
                as usize
    );
    assert!(
        core::mem::align_of::<panel_event_notifier_data>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_panel_event_notifier_data
                as usize
    );
    assert!(core::mem::offset_of!(panel_event_notification, notif_type) == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_panel_event_notification_notif_type as usize);
    assert!(core::mem::offset_of!(panel_event_notification, notif_data) == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_panel_event_notification_notif_data as usize);
    assert!(core::mem::offset_of!(panel_event_notifier_data, early_trigger) == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_panel_event_notifier_data_early_trigger as usize);
    assert!(
        core::mem::offset_of!(panel_event_notification, panel)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_panel_event_notification_panel
                as usize
    );
};

// The fields the callback reads, at the offsets of the 6.18 provider header; the popsicle
// provider lays the data out without the pointer member.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
const _: () = {
    assert!(core::mem::offset_of!(panel_event_notification, notif_type) == 0);
    assert!(
        core::mem::offset_of!(panel_event_notification, notif_data)
            + core::mem::offset_of!(panel_event_notification_data, early_trigger)
            == 16
    );
    assert!(core::mem::offset_of!(panel_event_notification, panel) == 40);
    assert!(core::mem::size_of::<panel_event_notification>() == 48);
};

/// The C type of the panel notifier callback.
pub(super) type PanelHandler =
    unsafe extern "C" fn(PanelTag, *mut panel_event_notification, *mut c_void);

/// Typed ABI alias for panel register.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(super) type PanelRegister = unsafe extern "C" fn(
    PanelTag,
    PanelClient,
    *mut bindings::drm_panel,
    PanelHandler,
    *mut c_void,
) -> *mut c_void;

/// Typed ABI alias for panel unregister.
#[cfg(not(MODULE))]
type PanelUnregister = unsafe extern "C" fn(*mut c_void);

/// Foreign representation of panel event notifier data.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notifier_data {
    old_fps: i32,
    new_fps: i32,
    pub(super) early_trigger: bool,
}

/// Foreign representation of panel event notification.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notification {
    pub(super) notif_type: u32,
    pub(super) notif_data: panel_event_notifier_data,
    panel: *mut bindings::drm_panel,
}

/// Notification data of the aurora 6.18 provider (soc-sm8850 panel_event_notifier.h, with
/// CONFIG_QCOM_PANEL_EVENT_NOTIFIER): the pointer member makes it 8-aligned.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notification_data {
    old_fps: u32,
    new_fps: u32,
    pub(super) early_trigger: bool,
    lcd_ctl_blank: *mut i32,
    data: u32,
}

/// Notification of the aurora 6.18 provider; the struct name is part of the callback's kCFI type.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notification {
    pub(super) notif_type: u32,
    pub(super) notif_data: panel_event_notification_data,
    panel: *mut bindings::drm_panel,
}

/// Stock panel register, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
pub(super) struct LegacyPanelRegister;

// SAFETY: the stock export has the prototype that indirect_call! checks.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyPanelRegister {
    type Function = PanelRegister;

    const NAME: &'static CStr = c"panel_event_notifier_register";
}

/// Stock panel unregister, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
pub(super) struct LegacyPanelUnregister;

// SAFETY: the stock export has the prototype that indirect_call! checks.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyPanelUnregister {
    type Function = PanelUnregister;

    const NAME: &'static CStr = c"panel_event_notifier_unregister";
}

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
            lunar::error::from_err_ptr(unsafe { bindings::node_panel_at(node.as_ptr(), index) })?;
        Ok(NonNull::new(raw).map(Self))
    }

    /// Registers a notifier if both panel provider functions are available.
    #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
    pub(crate) fn subscribe(&self) -> Result<Option<PanelRegistration>> {
        #[cfg(MODULE)]
        let lookup = (
            RawSymbol::get(c"panel_event_notifier_register"),
            RawSymbol::get(c"panel_event_notifier_unregister"),
        );
        #[cfg(not(MODULE))]
        let lookup = (legacy(), legacy());
        match lookup {
            (Some(register), Some(unregister)) => {
                panel_register(self.0.as_ptr(), register, unregister).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Registers the notifier with the provider that the HyperOS 3 module links, as client 15
    /// (`PANEL_EVENT_NOTIFIER_CLIENT_MM` of the soc-sm8850 provider; each slot takes one client).
    #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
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

impl Drop for PanelRegistration {
    fn drop(&mut self) {
        panel_unregister(self);
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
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
    if let Err(error) = lunar::error::from_err_ptr(cookie) {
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

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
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
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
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
        crate::screen::screen_event(tag.0 as i32, false, 0, false);
        return;
    }
    // SAFETY: the audited provider retains this notification throughout this callback.
    let (event, early) = unsafe {
        (
            (*notification).notif_type as i32,
            (*notification).notif_data.early_trigger,
        )
    };
    crate::screen::screen_event(tag.0 as i32, true, event, early);
}

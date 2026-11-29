// SPDX-License-Identifier: GPL-2.0
//! Xiaomi MCA provider calls, the HyperOS 3 charger chain and the panel notifier ABI.

use super::*;

// Xiaomi's provider ABI is private to this module. The shared symbol layer only
// retains untyped addresses/module references; these wrappers supply the contract.

// SAFETY: the stock prototypes use these unsigned C enum identities; the gate compares
// the emitted indirect calls with this module's C ABI witnesses in build_abi.h.
lunar::__lunar_hook_enum! { unsafe;
    pub(super) struct PanelTag: u32, c_name: "panel_event_notifier_tag", encoding: "24panel_event_notifier_tag";
}

// SAFETY: same ABI requirement as PanelTag, with the distinct stock client enum tag.
lunar::__lunar_hook_enum! { unsafe;
    pub(super) struct PanelClient: u32, c_name: "panel_event_notifier_client", encoding: "27panel_event_notifier_client";
}

/// Foreign representation of panel event notifier data.
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notifier_data {
    old_fps: i32,
    new_fps: i32,
    pub(super) early_trigger: bool,
}

/// Foreign representation of panel event notification.
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notification {
    pub(super) notif_type: u32,
    pub(super) notif_data: panel_event_notifier_data,
    panel: *mut bindings::drm_panel,
}

// Match the module-owned C declaration on every build as well.
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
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

/// Notification data of the aurora 6.18 provider (soc-sm8850 panel_event_notifier.h, with
/// CONFIG_QCOM_PANEL_EVENT_NOTIFIER): the pointer member makes it 8-aligned.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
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
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
#[allow(non_camel_case_types, reason = "keeps the stock C struct name")]
#[repr(C)]
pub(super) struct panel_event_notification {
    pub(super) notif_type: u32,
    pub(super) notif_data: panel_event_notification_data,
    panel: *mut bindings::drm_panel,
}

// The fields the callback reads, at the offsets of the 6.18 provider header; the popsicle
// provider lays the data out without the pointer member.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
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
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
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

/// Typed ABI alias for the MCA scene setter.
#[cfg(not(MODULE))]
type McaScene = unsafe extern "C" fn(i32);

/// Typed ABI alias for the MCA event notifier.
#[cfg(not(MODULE))]
type McaEvent = unsafe extern "C" fn(u32, c_ulong, *mut c_void);

/// Stock panel register, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
pub(super) struct LegacyPanelRegister;

// SAFETY: the stock export has the prototype that indirect_call! checks.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyPanelRegister {
    type Function = PanelRegister;

    const NAME: &'static CStr = c_str!("panel_event_notifier_register");
}

/// Stock panel unregister, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
pub(super) struct LegacyPanelUnregister;

// SAFETY: the stock export has the prototype that indirect_call! checks.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyPanelUnregister {
    type Function = PanelUnregister;

    const NAME: &'static CStr = c_str!("panel_event_notifier_unregister");
}

/// Stock MCA scene setter, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
struct LegacyScene;

// SAFETY: the stock export is void(int), checked against the C witness.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyScene {
    type Function = McaScene;

    const NAME: &'static CStr = c_str!("mca_smartchg_set_scene");
}

/// Stock MCA event notifier, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
struct LegacyEvent;

// SAFETY: the stock export is void(unsigned int, unsigned long, void *), checked against the
// C witness.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyEvent {
    type Function = McaEvent;

    const NAME: &'static CStr = c_str!("mca_event_block_notify");
}

/// Looks a stock export up through the legacy list that build_abi.h writes for the built-in
/// form: the stock exports are not GPL-only, which `__symbol_get` requires.
#[cfg(not(MODULE))]
pub(super) fn legacy<P: lunar::symbol::Provider>() -> Option<Symbol<P>> {
    // SAFETY: the name is terminated and listed for its stock module; the lookup takes one
    // module reference for a non-NULL result.
    let raw = unsafe { generated::lunar_symbol_get_legacy(P::NAME.as_char_ptr().cast()) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: the lookup returned P::NAME with one reference, which Symbol puts on drop; P
    // supplies the audited prototype.
    Some(unsafe { Symbol::<P>::from_acquired(raw) })
}

/// Copies only scalar input; the void(int) provider consumes it synchronously.
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_mca_scene_call"]
pub(crate) fn mca_scene(value: i32) -> bool {
    #[cfg(MODULE)]
    let Some(symbol) = RawSymbol::get(c_str!("mca_smartchg_set_scene")) else {
        return false;
    };
    #[cfg(not(MODULE))]
    let Some(symbol) = legacy::<LegacyScene>() else {
        return false;
    };
    // SAFETY: stock and harness providers have void(int), checked against the C witness;
    // symbol retains their module/code until this synchronous call finishes.
    unsafe {
        #[cfg(MODULE)]
        let call: unsafe extern "C" fn(i32) = core::mem::transmute(symbol.as_ptr());
        #[cfg(not(MODULE))]
        let call = symbol.function();
        call(value);
    }
    true
}

/// The thermal-only MCA event passes a stack integer consumed during this call.
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_mca_event_call"]
pub(crate) fn mca_event(mut value: i32) -> bool {
    #[cfg(MODULE)]
    let Some(symbol) = RawSymbol::get(c_str!("mca_event_block_notify")) else {
        return false;
    };
    #[cfg(not(MODULE))]
    let Some(symbol) = legacy::<LegacyEvent>() else {
        return false;
    };
    // SAFETY: audited void(unsigned int,unsigned long,void*) ABI, with no retained data;
    // the handle pins provider code and the initialized integer remains live through return.
    unsafe {
        #[cfg(MODULE)]
        let call: unsafe extern "C" fn(u32, c_ulong, *mut c_void) =
            core::mem::transmute(symbol.as_ptr());
        #[cfg(not(MODULE))]
        let call = symbol.function();
        // Stock sends event 63 from both the board_sensor_temp and the mi_thermal_qos_level
        // store; mca_connector_antiburn accepts only 63 from OS4.0.6.0 on.
        call(6, 63, ptr::from_mut(&mut value).cast());
    }
    true
}

/// Charger event 0 of qti_battery_charger: the board temperature, in degrees.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) const CHARGER_BOARD_TEMP: u8 = 0;

/// Charger event 1 of qti_battery_charger: the thermal scene.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) const CHARGER_THERMAL_SCENE: u8 = 1;

/// Calls the charger notifier chain of qti_battery_charger, which the HyperOS 3 module links;
/// returns the chain's result. Sleeps: the charger writes the value to its firmware.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) fn charger_event(event: u8, value: i32) -> i32 {
    // SAFETY: int(unsigned long, int), the provider's own prototype; the chain passes its own
    // copy of the scalar to the synchronous callbacks and retains nothing.
    unsafe { generated::charger_notifier_call_chain(event.into(), value) }
}

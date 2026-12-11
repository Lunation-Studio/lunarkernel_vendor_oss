// SPDX-License-Identifier: GPL-2.0
//! Private r73 thermal layouts and Xiaomi provider ABI. Every copied field is checked
//! against Clang layout constants generated from the actual headers on every build.
//! The HyperOS 3 form reads no private layout: it finds the thermal class through a
//! device-tree thermal zone and imports the panel and charger providers directly.
#![allow(unsafe_code)]

#[cfg(all(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3, not(MODULE)))]
compile_error!("the HyperOS 3 form of the thermal interface is a module");

use core::ptr::{
    self,
    NonNull, //
};

use lunar::ffi::c_void;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use lunar::ffi::c_ulong;

use lunar::{
    prelude::*,
    str::CStr, //
};

#[cfg(all(MODULE, not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)))]
use lunar::symbol::RawSymbol;

#[cfg(not(MODULE))]
use lunar::symbol::Symbol;

use lunar::{
    bindings,
    device::Device,
    of::Node, //
};

#[cfg(all(MODULE, not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)))]
use screen::PanelRegister;

pub(super) use screen::Panel;

#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(super) use charger::{
    charger_event,
    CHARGER_BOARD_TEMP,
    CHARGER_THERMAL_SCENE, //
};

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(super) use charger::{
    mca_event,
    mca_scene, //
};

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(super) use zones::xpu_limit;

pub(super) use zones::ThermalDevice;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[allow(
    dead_code,
    non_camel_case_types,
    reason = "C-named layout mirrors; not every field is read on every build"
)]
mod layout;

mod charger;

mod screen;

mod zones;

/// The provider and thermal class declarations of `ffi/bindings.h`.
mod generated {
    #![allow(
        dead_code,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        unused_imports,
        reason = "bindgen output keeps the C names; which items a build uses depends on the branch, the module form and the stock_os3 option"
    )]
    #![cfg_attr(
        not(CONFIG_LOCKDEP),
        allow(
            improper_ctypes,
            reason = "without CONFIG_LOCKDEP, device and device_node hold an empty lockdep_map, which rustc rejects behind an extern pointer"
        )
    )]

    use super::screen::{
        PanelClient as panel_event_notifier_client,
        PanelHandler as panel_event_notifier_handler,
        PanelTag as panel_event_notifier_tag, //
    };
    use lunar::bindings::{
        device,
        device_node,
        drm_panel, //
    };

    include!("ffi_bindings.rs");
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod thermal_max_route {
    use super::*;

    lunar::indirect_call! {
        ROUTE: unsafe extern "C" fn(*mut layout::thermal_cooling_device, *mut c_ulong) -> i32 {
            function: super::zones::thermal_max,
            caller: c"ti_thermal_max",
            reference: c"lunar_rust_helper_type_thermal_max",
            logical: c"ti_instance_get_max",
        },
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod panel_register_route {
    use super::*;

    lunar::indirect_call! {
        ROUTE: fn(*mut bindings::drm_panel, PanelRegisterRef, PanelUnregisterRef) -> Result<PanelRegistration> {
            function: super::screen::panel_register,
            caller: c"ti_panel_register_call",
            reference: c"lunar_rust_helper_type_panel_register",
            logical: c"ti_panel_register",
        },
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod panel_unregister_route {
    use super::*;

    lunar::indirect_call! {
        ROUTE: fn(&mut PanelRegistration) {
            function: super::screen::panel_unregister,
            caller: c"ti_panel_unregister_call",
            reference: c"lunar_rust_helper_type_panel_unregister",
            logical: c"ti_panel_unregister",
        },
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod mca_scene_route {
    lunar::indirect_call! {
        ROUTE: fn(i32) -> bool {
            function: super::charger::mca_scene,
            caller: c"ti_mca_scene_call",
            reference: c"lunar_rust_helper_type_mca_scene",
            logical: c"ti_mca_scene",
        },
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod mca_event_route {
    lunar::indirect_call! {
        ROUTE: fn(i32) -> bool {
            function: super::charger::mca_event,
            caller: c"ti_mca_event_call",
            reference: c"lunar_rust_helper_type_mca_event",
            logical: c"ti_mca_event",
        },
    }
}

// The popsicle form needs the android16-6.12 thermal patch and private layouts.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
const _: () = assert!(
    generated::LINUX_VERSION_CODE < (6 << 16) + (13 << 8),
    "android17-6.18 needs the stock_os3 option"
);

/// The provider-module reference of a panel notifier function: `__symbol_get` in the module
/// form, the listed legacy lookup built in (the stock exports are not GPL-only).
#[cfg(all(MODULE, not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)))]
type PanelRegisterRef = RawSymbol;

/// See [`PanelRegisterRef`].
#[cfg(all(MODULE, not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)))]
type PanelUnregisterRef = RawSymbol;

/// See [`PanelRegisterRef`].
#[cfg(not(MODULE))]
type PanelRegisterRef = Symbol<screen::LegacyPanelRegister>;

/// See [`PanelRegisterRef`].
#[cfg(not(MODULE))]
type PanelUnregisterRef = Symbol<screen::LegacyPanelUnregister>;

/// Owns both symbol references until unregister returns. A successful registration permanently
/// pins this module, even for NULL cookies: the provider cannot drain a copied trigger callback.
/// The HyperOS 3 form links the provider, which therefore stays loaded while this module is.
// Keep the type at ffi scope for the kCFI signatures of the provider thunks.
pub(crate) struct PanelRegistration {
    #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
    _register: PanelRegisterRef,
    #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
    unregister: PanelUnregisterRef,
    cookie: *mut c_void,
}

/// Looks a stock export up through the legacy list that build_abi.h writes for the built-in
/// form: the stock exports are not GPL-only, which `__symbol_get` requires.
#[cfg(not(MODULE))]
pub(super) fn legacy<P: lunar::symbol::Provider>() -> Option<Symbol<P>> {
    // SAFETY: the name is terminated and listed for its stock module; the lookup takes one
    // module reference for a non-NULL result.
    let raw = unsafe { generated::lunar_symbol_get_legacy(P::NAME.as_ptr().cast()) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: the lookup returned P::NAME with one reference, which Symbol puts on drop; P
    // supplies the audited prototype.
    Some(unsafe { Symbol::<P>::from_acquired(raw) })
}

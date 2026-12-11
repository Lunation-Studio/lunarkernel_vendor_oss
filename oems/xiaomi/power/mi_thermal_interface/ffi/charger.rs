// SPDX-License-Identifier: GPL-2.0
//! Xiaomi MCA provider calls and the HyperOS 3 charger chain.

use super::*;

// Xiaomi's provider ABI is private to this module. The shared symbol layer only
// retains untyped addresses/module references; these wrappers supply the contract.

/// Typed ABI alias for the MCA scene setter.
#[cfg(not(MODULE))]
type McaScene = unsafe extern "C" fn(i32);

/// Typed ABI alias for the MCA event notifier.
#[cfg(not(MODULE))]
type McaEvent = unsafe extern "C" fn(u32, c_ulong, *mut c_void);

/// Charger event 0 of qti_battery_charger: the board temperature, in degrees.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) const CHARGER_BOARD_TEMP: u8 = 0;

/// Charger event 1 of qti_battery_charger: the thermal scene.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) const CHARGER_THERMAL_SCENE: u8 = 1;

/// Stock MCA scene setter, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
struct LegacyScene;

// SAFETY: the stock export is void(int), checked against the C witness.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyScene {
    type Function = McaScene;

    const NAME: &'static CStr = c"mca_smartchg_set_scene";
}

/// Stock MCA event notifier, for the listed legacy lookup of the built-in form.
#[cfg(not(MODULE))]
struct LegacyEvent;

// SAFETY: the stock export is void(unsigned int, unsigned long, void *), checked against the
// C witness.
#[cfg(not(MODULE))]
unsafe impl lunar::symbol::Provider for LegacyEvent {
    type Function = McaEvent;

    const NAME: &'static CStr = c"mca_event_block_notify";
}

/// Copies only scalar input; the void(int) provider consumes it synchronously.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_mca_scene_call"]
pub(crate) fn mca_scene(value: i32) -> bool {
    #[cfg(MODULE)]
    let Some(symbol) = RawSymbol::get(c"mca_smartchg_set_scene") else {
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
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[inline(never)]
#[export_name = "ti_mca_event_call"]
pub(crate) fn mca_event(mut value: i32) -> bool {
    #[cfg(MODULE)]
    let Some(symbol) = RawSymbol::get(c"mca_event_block_notify") else {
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

/// Calls the charger notifier chain of qti_battery_charger, which the HyperOS 3 module links;
/// returns the chain's result. Sleeps: the charger writes the value to its firmware.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) fn charger_event(event: u8, value: i32) -> i32 {
    // SAFETY: int(unsigned long, int), the provider's own prototype; the chain passes its own
    // copy of the scalar to the synchronous callbacks and retains nothing.
    unsafe { generated::charger_notifier_call_chain(event.into(), value) }
}

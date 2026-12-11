// SPDX-License-Identifier: GPL-2.0
//! The USB online state from the power-supply notifier and the MCA and charger providers
//! that the mailbox stores feed.

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use core::sync::atomic::AtomicBool;

use core::sync::atomic::{
    AtomicI32,
    Ordering, //
};

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use lunar::ffi::c_long;

#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
use lunar::parse::Input;

use lunar::{
    power_supply::Supply,
    prelude::*,
    sync::{
        Arc,
        StaticMutex, //
    },
    workqueue::{
        DelayedWork,
        DelayedWorkFn,
        WorkContext, //
    }, //
};

use crate::ffi;

use crate::mailbox::notify;

#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
use crate::mailbox::{
    locked,
    string_slot, //
};

pub(crate) struct UsbWork;

impl DelayedWorkFn for UsbWork {
    fn run(&self, _: &WorkContext<'_>) {
        // Snapshot the pair together; release the mailbox before notifying sysfs readers.
        let (value, error) = {
            let _guard = USB_SAMPLE_LOCK.lock().expect("USB sample initialized");
            (
                USB_SAMPLE_VALUE.load(Ordering::Relaxed),
                USB_SAMPLE_ERROR.load(Ordering::Relaxed),
            )
        };
        if error == 0 {
            USB_ONLINE.store(value, Ordering::Release);
            notify(c"usb_online");
        } else {
            pr_err!("usb online read error:{}\n", error);
        }
    }
}

pub(crate) struct UsbObserver(pub(crate) Arc<DelayedWork<UsbWork>>);

impl lunar::notifier::SupplyObserver for UsbObserver {
    fn event(&self, supply: Option<&Supply<'_>>) -> i32 {
        if let Some(supply) = supply.filter(|supply| supply.named(c"usb")) {
            // The subsystem retains the provider only through this callback. Never queue a
            // supply/device/function pointer: unregister drains changed_work, not our worker.
            let sample = supply.online();
            {
                let _guard = USB_SAMPLE_LOCK.lock().expect("USB sample initialized");
                match sample {
                    Ok(value) => {
                        USB_SAMPLE_VALUE.store(value, Ordering::Relaxed);
                        USB_SAMPLE_ERROR.store(0, Ordering::Relaxed);
                    }
                    Err(error) => USB_SAMPLE_ERROR.store(error.to_errno(), Ordering::Relaxed),
                }
            }
            self.0.schedule(0);
        }
        1
    }
}

pub(crate) static USB_ONLINE: AtomicI32 = AtomicI32::new(0);

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
static SCENE_WARNED: AtomicBool = AtomicBool::new(false);

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
static EVENT_WARNED: AtomicBool = AtomicBool::new(false);

// The mailbox contains only the last copied property result (negative errno or value).
static USB_SAMPLE_VALUE: AtomicI32 = AtomicI32::new(0);

static USB_SAMPLE_ERROR: AtomicI32 = AtomicI32::new(0);

pub(crate) static USB_SAMPLE_LOCK: StaticMutex<()> = StaticMutex::new(());

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(crate) fn mca_scene(value: c_long) {
    if !ffi::mca_scene(value as i32) && !SCENE_WARNED.swap(true, Ordering::Relaxed) {
        pr_err!("mca_smartchg_set_scene provider unavailable\n");
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(crate) fn mca_event(value: i32) {
    if !ffi::mca_event(value) && !EVENT_WARNED.swap(true, Ordering::Relaxed) {
        pr_err!("mca_event_block_notify provider unavailable\n");
    }
}

/// The HyperOS 3 mailbox store. Saves like the popsicle one, then sends the scene (id 3) and the
/// board temperature (id 7) to the charger chain, which handles event 1 itself (firmware write
/// and the MCA_SMARTCHG_SCENE uevent). The chain sleeps in its firmware writes, so it runs after
/// the mailbox lock is dropped; stock calls it without a lock.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) fn store_charger(id: u32, input: &Input) {
    let event = locked(|state| {
        if let Some(slot) = string_slot(id) {
            let data = input.bytes();
            let n = data.len().min(127);
            state.strings[slot].fill(0);
            state.strings[slot][..n].copy_from_slice(&data[..n]);
            state.lengths[slot] = n;
            // Stock sends the original input as an int, divided by 100 toward zero.
            (id == 7).then(|| {
                let temp = lunar::parse::simple_long(input.cstr()) as i32;
                (ffi::CHARGER_BOARD_TEMP, temp / 100)
            })
        } else if let Some(value) = state.integers.get_mut(id as usize) {
            let parsed = lunar::parse::simple_long(input.cstr());
            *value = parsed as i32;
            // Stock sends the saved scene, the low 32 bits of the parsed value.
            (id == 3).then_some((ffi::CHARGER_THERMAL_SCENE, parsed as i32))
        } else {
            None
        }
    });
    let Some((event, value)) = event else {
        return;
    };
    let result = ffi::charger_event(event, value);
    // Stock ignores the scene result.
    if event == ffi::CHARGER_BOARD_TEMP && result != 0 {
        pr_err!(
            "thermal_board_sensor_temp_store: charger_notifier_call_chain error:{}\n",
            result
        );
    }
}

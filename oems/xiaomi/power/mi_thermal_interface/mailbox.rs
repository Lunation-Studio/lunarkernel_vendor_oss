// SPDX-License-Identifier: GPL-2.0
//! The thermal and power-save mailbox: the stored values, their sysfs nodes and the class
//! devices that carry them.

use core::sync::atomic::Ordering;

use lunar::{
    of::{
        Node,
        OwnedString, //
    },
    parse::Input,
    prelude::*,
    str::CStr,
    sync::StaticMutex,
    sysfs::{
        AttrGroup,
        DeviceGroup,
        SysfsBuf, //
    }, //
};

use crate::cpus::{
    cpu_limit,
    Cpu, //
};

use crate::charger::USB_ONLINE;

#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
use crate::charger::store_charger;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use crate::charger::{
    mca_event,
    mca_scene, //
};

use crate::ffi;

use crate::screen::SCREEN_STATE;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use crate::zones::xpu_limit;

pub(crate) struct State {
    pub(crate) integers: [i32; 39],
    pub(crate) strings: [[u8; 128]; 7],
    pub(crate) lengths: [usize; 7],
    pub(crate) sensor: Option<OwnedString>,
    pub(crate) cpus: [Option<Cpu>; 32],
    pub(crate) panel: Option<ffi::Panel>,
    pub(crate) registration: Option<ffi::PanelRegistration>,
    pub(crate) panel_attempted: bool,
    pub(crate) retries: i32,
    pub(crate) pending: [Option<u32>; 32],
}

struct FilesEntry<G: AttrGroup<Data = ()>> {
    group: DeviceGroup<G>,
    _device: ffi::ThermalDevice,
}

pub(crate) struct Files {
    thermal: Option<FilesEntry<ThermalAttrs>>,
    power: Option<FilesEntry<PowerAttrs>>,
}

pub(crate) static STATE: StaticMutex<State> = StaticMutex::new(State {
    integers: initial_integers(),
    strings: [[0; 128]; 7],
    lengths: [0; 7],
    sensor: None,
    cpus: [const { None }; 32],
    panel: None,
    registration: None,
    panel_attempted: false,
    retries: 10,
    pending: [None; 32],
});

pub(crate) static FILES: StaticMutex<Files> = StaticMutex::new(Files {
    thermal: None,
    power: None,
});

static DATA: () = ();

const fn initial_integers() -> [i32; 39] {
    let mut values = [0; 39];
    values[3] = -1;
    values[15] = -1;
    values[28] = 10;
    values[29] = 10;
    values[34] = -1;
    values[37] = -1;
    values[38] = -1;
    values
}

pub(crate) fn locked<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().expect("thermal state initialized"))
}

pub(crate) fn string_slot(id: u32) -> Option<usize> {
    match id {
        5 => Some(0),
        7 => Some(1),
        8 => Some(2),
        9 => Some(3),
        31 => Some(4),
        33 => Some(5),
        36 => Some(6),
        _ => None,
    }
}

fn show_value(_: &(), id: u32, output: &mut SysfsBuf<'_>) -> Result<usize> {
    match id {
        1 | 2 => Ok(0),
        4 => output.write_fmt(format_args!(
            "{}\n",
            SCREEN_STATE.load(Ordering::Acquire) as i32
        )),
        35 => output.write_fmt(format_args!("{}\n", USB_ONLINE.load(Ordering::Acquire))),
        30 => Ok(output.write_bytes(b"ABT-SENSOR")),
        6 => Ok(locked(|state| {
            output.write_bytes(state.sensor.as_ref().map_or(b"invalid", |s| s.to_bytes()))
        })),
        _ => locked(|state| {
            if let Some(slot) = string_slot(id) {
                Ok(output.write_bytes(&state.strings[slot][..state.lengths[slot]]))
            } else if let Some(&value) = state.integers.get(id as usize) {
                output.write_fmt(format_args!("{}\n", value))
            } else {
                Err(EINVAL)
            }
        }),
    }
}

fn store_value(_: &(), id: u32, bytes: &[u8]) -> Result<usize> {
    let input = Input::new(bytes)?;
    if id == 1 {
        let (mut cpu, mut frequency) = (0, 0);
        if lunar::parse::sscanf_cpu_frequency(input.cstr(), &mut cpu, &mut frequency) != 2 {
            pr_err!("input param error, can not prase param\n");
            return Err(EINVAL);
        }
        locked(|state| cpu_limit(state, cpu, frequency));
    } else if id == 2 {
        #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
        xpu_limit(&input)?;
    } else {
        #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
        store_charger(id, &input);
        #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
        locked(|state| {
            if let Some(slot) = string_slot(id) {
                let data = input.bytes();
                let n = data.len().min(127);
                state.strings[slot].fill(0);
                state.strings[slot][..n].copy_from_slice(&data[..n]);
                state.lengths[slot] = n;
                if id == 7 || id == 36 {
                    mca_event(lunar::parse::simple_long(input.cstr()) as i32);
                }
            } else if let Some(value) = state.integers.get_mut(id as usize) {
                let parsed = lunar::parse::simple_long(input.cstr());
                *value = parsed as i32;
                if id == 3 {
                    mca_scene(parsed);
                }
            }
        });
    }
    Ok(bytes.len())
}

fn create_files<G: AttrGroup<Data = ()>>(name: &CStr, create_name: &str) -> Result<FilesEntry<G>> {
    pr_err!("start to create_thermal_message_node level\n");
    let device = ffi::ThermalDevice::new(name).inspect_err(|_| {
        pr_err!("Unable to create_thermal_message_node\n");
    })?;
    let group = DeviceGroup::new(device.device(), &DATA).inspect_err(|error| {
        pr_err!(
            "{} ERROR: Cannot create sysfs structure!:{}\n",
            create_name,
            error.to_errno()
        );
    })?;
    Ok(FilesEntry {
        group,
        _device: device,
    })
}

pub(crate) fn files_init() {
    // Create/drain outside FILES: a store may synchronously notify and need FILES too.
    if FILES.lock().expect("files initialized").thermal.is_none() {
        if let Ok(entry) = create_files(c"thermal_message", "create_thermal_message_node") {
            FILES.lock().expect("files initialized").thermal = Some(entry);
        }
    }
    if FILES.lock().expect("files initialized").power.is_none() {
        if Node::by_name(c"power_save").is_none() {
            pr_err!(
                "mi_thermal_interface_init:Thermal: Can not parse mi_powersave node, return -22\n"
            );
        }
        if let Ok(entry) = create_files(c"power_save", "create_mi_powersave_node") {
            FILES.lock().expect("files initialized").power = Some(entry);
        }
    }
}

pub(crate) fn devices_ready() -> bool {
    let files = FILES.lock().expect("files initialized");
    files.thermal.is_some() && files.power.is_some()
}

/// Retries the two devices once a thermal zone gives the thermal class (HyperOS 3 form; stock
/// has no such path and stays without the files).
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
pub(crate) fn files_retry() -> bool {
    if !ffi::ThermalDevice::class_ready() {
        return false;
    }
    files_init();
    devices_ready()
}

pub(crate) fn notify(name: &CStr) {
    if let Some(entry) = &FILES.lock().expect("files initialized").thermal {
        entry.group.notify(name);
    }
}

/// Removes both devices: the groups first, then the class devices.
pub(crate) fn files_exit() {
    let (thermal, power) = {
        let mut files = FILES.lock().expect("files initialized");
        (files.thermal.take(), files.power.take())
    };
    pr_err!("destroy_thermal_message_node:destroy_thermal_message_node");
    drop(thermal);
    pr_err!("destroy_mi_powersave_node:destroy_mi_powersave_node");
    drop(power);
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
lunar::sysfs! {
    ThermalAttrs {
        show: show_value,
        store: store_value,
        temp_state {
            index: 0,
            perm: 0o664,
        },
        cpu_limits {
            index: 1,
            perm: 0o664,
        },
        xpu_upper_level_limit {
            index: 2,
            perm: 0o664,
        },
        sconfig {
            index: 3,
            perm: 0o664,
        },
        screen_state {
            index: 4,
            perm: 0o664,
            store: none,
        },
        boost {
            index: 5,
        },
        board_sensor {
            index: 6,
            perm: 0o664,
            store: none,
        },
        board_sensor_temp {
            index: 7,
            perm: 0o664,
        },
        board_sensor_second_temp {
            index: 8,
            perm: 0o664,
        },
        board_sensor_other_temp {
            index: 9,
            perm: 0o664,
        },
        balance_mode {
            index: 10,
            perm: 0o664,
        },
        modem_limit {
            index: 11,
            perm: 0o664,
        },
        wifi_limit {
            index: 12,
            perm: 0o664,
        },
        flash_state {
            index: 13,
            perm: 0o664,
        },
        torch_level {
            index: 14,
            perm: 0o664,
        },
        torch_real_level {
            index: 15,
            perm: 0o664,
        },
        thermal_max_brightness {
            index: 16,
            perm: 0o664,
        },
        display_therm_temp {
            index: 17,
            perm: 0o664,
        },
        voice_limit {
            index: 18,
            perm: 0o664,
        },
        super_hdr {
            index: 19,
            perm: 0o664,
        },
        cloud_game {
            index: 20,
            perm: 0o664,
        },
        dynamic_tj {
            index: 21,
            perm: 0o664,
        },
        market_download_limit {
            index: 22,
            perm: 0o664,
        },
        board_sensor_temp_comp {
            index: 23,
            perm: 0o664,
        },
        poor_modem_limit {
            index: 24,
            perm: 0o664,
        },
        cpu_nolimit_temp {
            index: 25,
            perm: 0o664,
        },
        ntn_limit {
            index: 26,
            perm: 0o664,
        },
        modem_level {
            index: 27,
            perm: 0o664,
        },
        special_cpu_limit {
            index: 28,
            perm: 0o664,
        },
        temp_aware {
            index: 29,
            perm: 0o664,
        },
        ambient_sensor {
            index: 30,
            perm: 0o664,
            store: none,
        },
        ambient_sensor_temp {
            index: 31,
            perm: 0o664,
        },
        boot_complete {
            index: 32,
            perm: 0o664,
        },
        board_sensor_charge_temp {
            index: 33,
            perm: 0o664,
        },
        charger_temp {
            index: 34,
            perm: 0o664,
        },
        usb_online {
            index: 35,
            perm: 0o664,
            store: none,
        },
        mi_thermal_qos_level {
            index: 36,
            perm: 0o664,
        },
    },
}

// The 29 HyperOS 3 attributes in stock order: the popsicle set without xpu_upper_level_limit,
// super_hdr, cloud_game, dynamic_tj, special_cpu_limit, temp_aware, board_sensor_charge_temp
// and mi_thermal_qos_level; same ids, so show and store are shared.
#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
lunar::sysfs! {
    ThermalAttrs {
        show: show_value,
        store: store_value,
        temp_state {
            index: 0,
            perm: 0o664,
        },
        cpu_limits {
            index: 1,
            perm: 0o664,
        },
        sconfig {
            index: 3,
            perm: 0o664,
        },
        screen_state {
            index: 4,
            perm: 0o664,
            store: none,
        },
        boost {
            index: 5,
        },
        board_sensor {
            index: 6,
            perm: 0o664,
            store: none,
        },
        board_sensor_temp {
            index: 7,
            perm: 0o664,
        },
        board_sensor_second_temp {
            index: 8,
            perm: 0o664,
        },
        board_sensor_other_temp {
            index: 9,
            perm: 0o664,
        },
        balance_mode {
            index: 10,
            perm: 0o664,
        },
        modem_limit {
            index: 11,
            perm: 0o664,
        },
        wifi_limit {
            index: 12,
            perm: 0o664,
        },
        flash_state {
            index: 13,
            perm: 0o664,
        },
        torch_level {
            index: 14,
            perm: 0o664,
        },
        torch_real_level {
            index: 15,
            perm: 0o664,
        },
        thermal_max_brightness {
            index: 16,
            perm: 0o664,
        },
        display_therm_temp {
            index: 17,
            perm: 0o664,
        },
        voice_limit {
            index: 18,
            perm: 0o664,
        },
        market_download_limit {
            index: 22,
            perm: 0o664,
        },
        board_sensor_temp_comp {
            index: 23,
            perm: 0o664,
        },
        poor_modem_limit {
            index: 24,
            perm: 0o664,
        },
        cpu_nolimit_temp {
            index: 25,
            perm: 0o664,
        },
        ntn_limit {
            index: 26,
            perm: 0o664,
        },
        modem_level {
            index: 27,
            perm: 0o664,
        },
        ambient_sensor {
            index: 30,
            perm: 0o664,
            store: none,
        },
        ambient_sensor_temp {
            index: 31,
            perm: 0o664,
        },
        boot_complete {
            index: 32,
            perm: 0o664,
        },
        charger_temp {
            index: 34,
            perm: 0o664,
        },
        usb_online {
            index: 35,
            perm: 0o664,
            store: none,
        },
    },
}

lunar::sysfs! {
    PowerAttrs {
        show: show_value,
        store: store_value,
        powersave_mode {
            index: 37,
            perm: 0o664,
        },
        power_level {
            index: 38,
            perm: 0o664,
        },
    },
}

// SPDX-License-Identifier: GPL-2.0
//! r73 thermal core C layouts.

use lunar::bindings::*;

type thermal_device_mode = u32;

type thermal_trip_type = u32;

type thermal_notify_event = u32;

/// The thermal zone params values used at the boundary.
pub(super) enum thermal_zone_params {}

/// The thermal governor values used at the boundary.
pub(super) enum thermal_governor {}

/// Foreign representation of thermal trip.
#[repr(C)]
pub(super) struct thermal_trip {
    pub(super) temperature: lunar::ffi::c_int,
    pub(super) hysteresis: lunar::ffi::c_int,
    pub(super) type_: thermal_trip_type,
    pub(super) flags: u8_,
    pub(super) priv_: *mut lunar::ffi::c_void,
}

/// Foreign representation of thermal zone device ops.
#[repr(C)]
pub(super) struct thermal_zone_device_ops {
    pub(super) should_bind: *mut lunar::ffi::c_void,
    pub(super) get_temp: *mut lunar::ffi::c_void,
    pub(super) set_trips: *mut lunar::ffi::c_void,
    pub(super) change_mode: *mut lunar::ffi::c_void,
    pub(super) set_trip_temp: *mut lunar::ffi::c_void,
    pub(super) get_crit_temp: *mut lunar::ffi::c_void,
    pub(super) set_emul_temp: *mut lunar::ffi::c_void,
    pub(super) get_trend: *mut lunar::ffi::c_void,
    pub(super) hot: *mut lunar::ffi::c_void,
    pub(super) critical: *mut lunar::ffi::c_void,
    pub(super) __kabi_reserved1: u64_,
}

/// Foreign representation of thermal cooling device ops.
#[repr(C)]
pub(super) struct thermal_cooling_device_ops {
    pub(super) get_max_state:
        Option<unsafe extern "C" fn(*mut thermal_cooling_device, *mut lunar::ffi::c_ulong) -> i32>,
    pub(super) get_cur_state: *mut lunar::ffi::c_void,
    pub(super) set_cur_state: *mut lunar::ffi::c_void,
    pub(super) get_requested_power: *mut lunar::ffi::c_void,
    pub(super) state2power: *mut lunar::ffi::c_void,
    pub(super) power2state: *mut lunar::ffi::c_void,
    pub(super) __kabi_reserved1: u64_,
}

/// Foreign representation of thermal cooling device.
#[repr(C)]
pub(super) struct thermal_cooling_device {
    pub(super) id: lunar::ffi::c_int,
    pub(super) type_: *const lunar::ffi::c_char,
    pub(super) max_state: lunar::ffi::c_ulong,
    pub(super) device: device,
    pub(super) np: *mut device_node,
    pub(super) devdata: *mut lunar::ffi::c_void,
    pub(super) stats: *mut lunar::ffi::c_void,
    pub(super) ops: *const thermal_cooling_device_ops,
    pub(super) updated: bool_,
    pub(super) lock: mutex,
    pub(super) thermal_instances: list_head,
    pub(super) node: list_head,
    #[cfg(CONFIG_THERMAL_DEBUGFS)]
    pub(super) debugfs: *mut lunar::ffi::c_void,
    pub(super) __kabi_reserved1: u64_,
}

/// Foreign representation of thermal attr.
#[repr(C)]
pub(super) struct thermal_attr {
    pub(super) attr: device_attribute,
    pub(super) name: [lunar::ffi::c_char; 20usize],
}

/// Foreign representation of thermal trip attrs.
#[repr(C)]
pub(super) struct thermal_trip_attrs {
    pub(super) type_: thermal_attr,
    pub(super) temp: thermal_attr,
    pub(super) hyst: thermal_attr,
}

/// Foreign representation of thermal trip desc.
#[repr(C)]
pub(super) struct thermal_trip_desc {
    pub(super) trip: thermal_trip,
    pub(super) trip_attrs: thermal_trip_attrs,
    pub(super) notify_list_node: list_head,
    pub(super) thermal_instances: list_head,
    pub(super) notify_temp: lunar::ffi::c_int,
    pub(super) threshold: lunar::ffi::c_int,
}

/// Foreign representation of thermal zone device.
#[repr(C)]
pub(super) struct thermal_zone_device {
    pub(super) id: lunar::ffi::c_int,
    pub(super) type_: [lunar::ffi::c_char; 20usize],
    pub(super) device: device,
    pub(super) removal: completion,
    pub(super) resume: completion,
    pub(super) trips_attribute_group: attribute_group,
    pub(super) mode: thermal_device_mode,
    pub(super) devdata: *mut lunar::ffi::c_void,
    pub(super) num_trips: lunar::ffi::c_int,
    pub(super) passive_delay_jiffies: lunar::ffi::c_ulong,
    pub(super) polling_delay_jiffies: lunar::ffi::c_ulong,
    pub(super) recheck_delay_jiffies: lunar::ffi::c_ulong,
    pub(super) temperature: lunar::ffi::c_int,
    pub(super) last_temperature: lunar::ffi::c_int,
    pub(super) emul_temperature: lunar::ffi::c_int,
    pub(super) passive: lunar::ffi::c_int,
    pub(super) prev_low_trip: lunar::ffi::c_int,
    pub(super) prev_high_trip: lunar::ffi::c_int,
    pub(super) need_update: atomic_t,
    pub(super) ops: thermal_zone_device_ops,
    pub(super) tzp: *mut thermal_zone_params,
    pub(super) governor: *mut thermal_governor,
    pub(super) governor_data: *mut lunar::ffi::c_void,
    pub(super) ida: ida,
    pub(super) lock: mutex,
    pub(super) node: list_head,
    pub(super) poll_queue: delayed_work,
    pub(super) notify_event: thermal_notify_event,
    pub(super) state: u8_,
    #[cfg(CONFIG_THERMAL_DEBUGFS)]
    pub(super) debugfs: *mut lunar::ffi::c_void,
    pub(super) user_thresholds: list_head,
    pub(super) trips: [thermal_trip_desc; 0],
}

/// Foreign representation of thermal instance.
#[repr(C)]
pub(super) struct thermal_instance {
    pub(super) id: lunar::ffi::c_int,
    pub(super) name: [lunar::ffi::c_char; 20usize],
    pub(super) cdev: *mut thermal_cooling_device,
    pub(super) trip: *const thermal_trip,
    pub(super) initialized: bool_,
    pub(super) upper: lunar::ffi::c_ulong,
    pub(super) lower: lunar::ffi::c_ulong,
    pub(super) target: lunar::ffi::c_ulong,
    pub(super) attr_name: [lunar::ffi::c_char; 20usize],
    pub(super) attr: device_attribute,
    pub(super) weight_attr_name: [lunar::ffi::c_char; 20usize],
    pub(super) weight_attr: device_attribute,
    pub(super) trip_node: list_head,
    pub(super) cdev_node: list_head,
    pub(super) weight: lunar::ffi::c_uint,
    pub(super) upper_no_limit: bool_,
}

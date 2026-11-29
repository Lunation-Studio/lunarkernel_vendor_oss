// SPDX-License-Identifier: GPL-2.0
//! Compile-time checks against the staged C thermal headers.

use super::*;

#[cfg(any(
    not(CONFIG_ARM64),
    not(CONFIG_64BIT),
    not(CONFIG_THERMAL),
    CONFIG_RANDSTRUCT
))]
compile_error!("thermal FFI requires ARM64, 64BIT, THERMAL and no randomized C layouts");

// Each constant comes from the actual C header in this build, via lunar bindgen.
// Embedded kernel types come directly from bindings; unused callback slots only
// substitute pointer-sized storage. Both DEBUGFS configurations are represented.
const _: () = {
    assert!(
        core::mem::size_of::<layout::thermal_trip>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_trip as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_trip>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_trip as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip, temperature)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_temperature as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip, hysteresis)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_hysteresis as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip, type_)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_type as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip, flags)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_flags as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip, priv_)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_priv as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_zone_device_ops>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_zone_device_ops as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_zone_device_ops>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_zone_device_ops
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, should_bind)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_should_bind as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, get_temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_get_temp
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, set_trips)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_set_trips
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, change_mode)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_change_mode as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, set_trip_temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_set_trip_temp as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, get_crit_temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_get_crit_temp as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, set_emul_temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_set_emul_temp as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, get_trend)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_get_trend
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, hot)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_hot
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, critical)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops_critical
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device_ops, __kabi_reserved1)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops___kabi_reserved1 as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_cooling_device_ops>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_cooling_device_ops
                as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_cooling_device_ops>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_cooling_device_ops
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, get_max_state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_get_max_state as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, get_cur_state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_get_cur_state as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, set_cur_state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_set_cur_state as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, get_requested_power)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_get_requested_power as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, state2power)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_state2power as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, power2state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops_power2state as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device_ops, __kabi_reserved1)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops___kabi_reserved1 as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_cooling_device>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_cooling_device as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_cooling_device>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_cooling_device as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, id)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_id
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, type_)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_type
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, max_state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_max_state
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, device)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_device
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, np)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_np
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, devdata)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_devdata
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, stats)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_stats
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, ops)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_ops
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, updated)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_updated
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, lock)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_lock
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, thermal_instances)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_thermal_instances as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, node)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_node
                as usize
    );
    #[cfg(CONFIG_THERMAL_DEBUGFS)]
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, debugfs)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device_debugfs
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_cooling_device, __kabi_reserved1)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_cooling_device___kabi_reserved1 as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_attr>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_attr as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_attr>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_attr as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_attr, attr)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_attr_attr as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_attr, name)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_attr_name as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_trip_attrs>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_trip_attrs as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_trip_attrs>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_trip_attrs as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_attrs, type_)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_attrs_type as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_attrs, temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_attrs_temp as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_attrs, hyst)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_attrs_hyst as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_trip_desc>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_trip_desc as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_trip_desc>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_trip_desc as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, trip)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_trip as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, trip_attrs)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_trip_attrs
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, notify_list_node)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_notify_list_node
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, thermal_instances)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_thermal_instances as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, notify_temp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_notify_temp
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_trip_desc, threshold)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_trip_desc_threshold
                as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_zone_device>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_zone_device as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_zone_device>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_zone_device as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, id)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_id as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, type_)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_type as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, device)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_device
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, removal)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_removal
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, resume)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_resume
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, trips_attribute_group)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_trips_attribute_group as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, mode)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_mode as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, devdata)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_devdata
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, num_trips)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_num_trips
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, passive_delay_jiffies)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_passive_delay_jiffies as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, polling_delay_jiffies)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_polling_delay_jiffies as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, recheck_delay_jiffies)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_recheck_delay_jiffies as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, temperature)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_temperature
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, last_temperature)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_last_temperature as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, emul_temperature)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_emul_temperature as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, passive)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_passive
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, prev_low_trip)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_prev_low_trip
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, prev_high_trip)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_prev_high_trip
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, need_update)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_need_update
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, ops)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ops as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, tzp)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_tzp as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, governor)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_governor
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, governor_data)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_governor_data
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, ida)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_ida as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, lock)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_lock as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, node)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_node as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, poll_queue)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_poll_queue
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, notify_event)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_notify_event
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, state)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_state
                as usize
    );
    #[cfg(CONFIG_THERMAL_DEBUGFS)]
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, debugfs)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_debugfs
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, user_thresholds)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_user_thresholds as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_zone_device, trips)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_zone_device_trips
                as usize
    );
    assert!(
        core::mem::size_of::<layout::thermal_instance>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_SIZE_thermal_instance as usize
    );
    assert!(
        core::mem::align_of::<layout::thermal_instance>()
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_ALIGN_thermal_instance as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, id)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_id as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, name)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_name as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, cdev)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_cdev as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, trip)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_trip as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, initialized)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_initialized
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, upper)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_upper as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, lower)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_lower as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, target)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_target as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, attr_name)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_attr_name
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, attr)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_attr as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, weight_attr_name)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_weight_attr_name
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, weight_attr)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_weight_attr
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, trip_node)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_trip_node
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, cdev_node)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_cdev_node
                as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, weight)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_weight as usize
    );
    assert!(
        core::mem::offset_of!(layout::thermal_instance, upper_no_limit)
            == bindings::lunar_optional_layout_LUNAR_OPTIONAL_OFF_thermal_instance_upper_no_limit
                as usize
    );
};

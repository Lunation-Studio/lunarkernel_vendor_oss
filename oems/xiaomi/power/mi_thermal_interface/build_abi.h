/* SPDX-License-Identifier: GPL-2.0 */
/* Module-owned build metadata, installed through the v2 generic optional-ABI slot. */
#ifndef LUNAR_OPTIONAL_ABI_H
#define LUNAR_OPTIONAL_ABI_H

#include <lunar/xiaomi/mi_thermal_providers.h>
#ifdef __BINDGEN__
#include <../drivers/thermal/thermal_core.h>
/* checkpatch: allow COMPLEX_MACRO, MACRO_ARG_REUSE: This emits both enum entries for the type. */
#define TI_TYPE(T)                                  \
	LUNAR_OPTIONAL_SIZE_##T = sizeof(struct T), \
	LUNAR_OPTIONAL_ALIGN_##T = __alignof__(struct T),
/* checkpatch: allow COMPLEX_MACRO: This emits an enum entry. */
#define TI_FIELD(T, F) LUNAR_OPTIONAL_OFF_##T##_##F = offsetof(struct T, F),
// clang-format off: keep each ABI witness on its own line for review
enum lunar_optional_layout {
	TI_TYPE(thermal_trip)
	TI_FIELD(thermal_trip, temperature)
	TI_FIELD(thermal_trip, hysteresis)
	TI_FIELD(thermal_trip, type)
	TI_FIELD(thermal_trip, flags)
	TI_FIELD(thermal_trip, priv)
	TI_TYPE(thermal_zone_device_ops)
	TI_FIELD(thermal_zone_device_ops, should_bind)
	TI_FIELD(thermal_zone_device_ops, get_temp)
	TI_FIELD(thermal_zone_device_ops, set_trips)
	TI_FIELD(thermal_zone_device_ops, change_mode)
	TI_FIELD(thermal_zone_device_ops, set_trip_temp)
	TI_FIELD(thermal_zone_device_ops, get_crit_temp)
	TI_FIELD(thermal_zone_device_ops, set_emul_temp)
	TI_FIELD(thermal_zone_device_ops, get_trend)
	TI_FIELD(thermal_zone_device_ops, hot)
	TI_FIELD(thermal_zone_device_ops, critical)
	TI_FIELD(thermal_zone_device_ops, __kabi_reserved1)
	TI_TYPE(thermal_cooling_device_ops)
	TI_FIELD(thermal_cooling_device_ops, get_max_state)
	TI_FIELD(thermal_cooling_device_ops, get_cur_state)
	TI_FIELD(thermal_cooling_device_ops, set_cur_state)
	TI_FIELD(thermal_cooling_device_ops, get_requested_power)
	TI_FIELD(thermal_cooling_device_ops, state2power)
	TI_FIELD(thermal_cooling_device_ops, power2state)
	TI_FIELD(thermal_cooling_device_ops, __kabi_reserved1)
	TI_TYPE(thermal_cooling_device)
	TI_FIELD(thermal_cooling_device, id)
	TI_FIELD(thermal_cooling_device, type)
	TI_FIELD(thermal_cooling_device, max_state)
	TI_FIELD(thermal_cooling_device, device)
	TI_FIELD(thermal_cooling_device, np)
	TI_FIELD(thermal_cooling_device, devdata)
	TI_FIELD(thermal_cooling_device, stats)
	TI_FIELD(thermal_cooling_device, ops)
	TI_FIELD(thermal_cooling_device, updated)
	TI_FIELD(thermal_cooling_device, lock)
	TI_FIELD(thermal_cooling_device, thermal_instances)
	TI_FIELD(thermal_cooling_device, node)
#ifdef CONFIG_THERMAL_DEBUGFS
	TI_FIELD(thermal_cooling_device, debugfs)
#endif
	TI_FIELD(thermal_cooling_device, __kabi_reserved1)
	TI_TYPE(thermal_attr)
	TI_FIELD(thermal_attr, attr)
	TI_FIELD(thermal_attr, name)
	TI_TYPE(thermal_trip_attrs)
	TI_FIELD(thermal_trip_attrs, type)
	TI_FIELD(thermal_trip_attrs, temp)
	TI_FIELD(thermal_trip_attrs, hyst)
	TI_TYPE(thermal_trip_desc)
	TI_FIELD(thermal_trip_desc, trip)
	TI_FIELD(thermal_trip_desc, trip_attrs)
	TI_FIELD(thermal_trip_desc, notify_list_node)
	TI_FIELD(thermal_trip_desc, thermal_instances)
	TI_FIELD(thermal_trip_desc, notify_temp)
	TI_FIELD(thermal_trip_desc, threshold)
	TI_TYPE(thermal_zone_device)
	TI_FIELD(thermal_zone_device, id)
	TI_FIELD(thermal_zone_device, type)
	TI_FIELD(thermal_zone_device, device)
	TI_FIELD(thermal_zone_device, removal)
	TI_FIELD(thermal_zone_device, resume)
	TI_FIELD(thermal_zone_device, trips_attribute_group)
	TI_FIELD(thermal_zone_device, mode)
	TI_FIELD(thermal_zone_device, devdata)
	TI_FIELD(thermal_zone_device, num_trips)
	TI_FIELD(thermal_zone_device, passive_delay_jiffies)
	TI_FIELD(thermal_zone_device, polling_delay_jiffies)
	TI_FIELD(thermal_zone_device, recheck_delay_jiffies)
	TI_FIELD(thermal_zone_device, temperature)
	TI_FIELD(thermal_zone_device, last_temperature)
	TI_FIELD(thermal_zone_device, emul_temperature)
	TI_FIELD(thermal_zone_device, passive)
	TI_FIELD(thermal_zone_device, prev_low_trip)
	TI_FIELD(thermal_zone_device, prev_high_trip)
	TI_FIELD(thermal_zone_device, need_update)
	TI_FIELD(thermal_zone_device, ops)
	TI_FIELD(thermal_zone_device, tzp)
	TI_FIELD(thermal_zone_device, governor)
	TI_FIELD(thermal_zone_device, governor_data)
	TI_FIELD(thermal_zone_device, ida)
	TI_FIELD(thermal_zone_device, lock)
	TI_FIELD(thermal_zone_device, node)
	TI_FIELD(thermal_zone_device, poll_queue)
	TI_FIELD(thermal_zone_device, notify_event)
	TI_FIELD(thermal_zone_device, state)
#ifdef CONFIG_THERMAL_DEBUGFS
	TI_FIELD(thermal_zone_device, debugfs)
#endif
	TI_FIELD(thermal_zone_device, user_thresholds)
	TI_FIELD(thermal_zone_device, trips)
	TI_TYPE(thermal_instance)
	TI_FIELD(thermal_instance, id)
	TI_FIELD(thermal_instance, name)
	TI_FIELD(thermal_instance, cdev)
	TI_FIELD(thermal_instance, trip)
	TI_FIELD(thermal_instance, initialized)
	TI_FIELD(thermal_instance, upper)
	TI_FIELD(thermal_instance, lower)
	TI_FIELD(thermal_instance, target)
	TI_FIELD(thermal_instance, attr_name)
	TI_FIELD(thermal_instance, attr)
	TI_FIELD(thermal_instance, weight_attr_name)
	TI_FIELD(thermal_instance, weight_attr)
	TI_FIELD(thermal_instance, trip_node)
	TI_FIELD(thermal_instance, cdev_node)
	TI_FIELD(thermal_instance, weight)
	TI_FIELD(thermal_instance, upper_no_limit)
	TI_TYPE(panel_event_notifier_data)
	TI_FIELD(panel_event_notifier_data, early_trigger)
	TI_TYPE(panel_event_notification)
	TI_FIELD(panel_event_notification, notif_type)
	TI_FIELD(panel_event_notification, notif_data)
	TI_FIELD(panel_event_notification, panel)
};

// clang-format on

#undef TI_TYPE
#undef TI_FIELD
#endif /* __BINDGEN__ */
/* C-only type witnesses: metadata for the verifier, with no provider implementation.
 * Do not expose their prototypes through lunar's helper bindgen output. The HyperOS 3
 * form calls its providers directly and has no indirect calls to check.
 */
#if !defined(__BINDGEN__) && \
	!IS_ENABLED(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)
void lunar_rust_helper_type_mca_scene(int scene);
void lunar_rust_helper_type_mca_event(unsigned int type, unsigned long event,
				      void *data);
void *lunar_rust_helper_type_panel_register(
	enum panel_event_notifier_tag tag,
	enum panel_event_notifier_client client, struct drm_panel *panel,
	panel_event_notifier_handler callback, void *data);
void lunar_rust_helper_type_panel_unregister(void *cookie);
struct thermal_cooling_device;
int lunar_rust_helper_type_thermal_max(struct thermal_cooling_device *cdev,
				       unsigned long *max);
#ifdef LUNAR_ABI_WITNESS
LUNAR_ABI_WITNESS(void, lunar_rust_helper_type_mca_scene, (int scene),
		  /* void return */)
LUNAR_ABI_WITNESS(void, lunar_rust_helper_type_mca_event,
		  (unsigned int type, unsigned long event, void *data),
		  /* void return */)
LUNAR_ABI_WITNESS(void *, lunar_rust_helper_type_panel_register,
		  (enum panel_event_notifier_tag tag,
		   enum panel_event_notifier_client client,
		   struct drm_panel *panel,
		   panel_event_notifier_handler callback, void *data),
		  NULL)
LUNAR_ABI_WITNESS(void, lunar_rust_helper_type_panel_unregister, (void *cookie),
		  /* void return */)
LUNAR_ABI_WITNESS(int, lunar_rust_helper_type_thermal_max,
		  /* Match the cooling-device get_max_state signature. */
		  (struct thermal_cooling_device *cdev, unsigned long *max), 0)
#endif /* LUNAR_ABI_WITNESS */
#endif /* !__BINDGEN__ && !CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3 */
/*
 * Built in, the stock exports are looked up with lunar_symbol_get_legacy(): they are
 * EXPORT_SYMBOL, which __symbol_get refuses. This header is compiled into vmlinux once (the
 * rust/lunar witness unit), so each name is listed once. Reviewed exceptions, declared in
 * manifest.toml [abi] legacy_symbol_get.
 */
#if !defined(__BINDGEN__) &&                                          \
	IS_BUILTIN(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE) && \
	!IS_ENABLED(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)
#include <lunar/symbol_get.h>
LUNAR_SYMBOL_GET_ALLOW(panel_event_notifier_register, "panel_event_notifier");
LUNAR_SYMBOL_GET_ALLOW(panel_event_notifier_unregister, "panel_event_notifier");
LUNAR_SYMBOL_GET_ALLOW(mca_smartchg_set_scene, "mca_smart_charge");
LUNAR_SYMBOL_GET_ALLOW(mca_event_block_notify, "mca_event");
#endif

#endif

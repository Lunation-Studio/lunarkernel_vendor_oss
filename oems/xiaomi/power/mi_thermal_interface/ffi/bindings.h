/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Bindgen input for the provider and thermal class calls. Popsicle built in
 * looks the stock exports up with lunar_symbol_get_legacy() (declared only
 * without MODULE); the HyperOS 3 form imports the panel and charger functions
 * directly and finds the thermal class through a device-tree thermal zone.
 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MI_THERMAL_INTERFACE_BINDINGS_H
#define LUNAR_OEMS_XIAOMI_POWER_MI_THERMAL_INTERFACE_BINDINGS_H

#include <linux/version.h>
#include <linux/of.h>
#include <linux/thermal.h>
#include <lunar/symbol_get.h>

#include "../vendor_api.h"

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
struct thermal_zone_device *lunar_mihw_zone_get_by_name(const char *name);
#endif

/* Exported by qti_battery_charger; the provider declares it in its own source only. */
int charger_notifier_call_chain(unsigned long event, int val);

#endif

/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Fake power supplies of the core coordination test, for its Rust half:
 * lunar_test_usb (USB), lunar_test_wls (wireless) and lunar_test_bat
 * (battery) below the platform device lunar_coord_test. All start offline
 * and discharging. Process context.
 */
#ifndef LUNAR_TESTS_CORE_COORD_COORD_SOFT_H
#define LUNAR_TESTS_CORE_COORD_COORD_SOFT_H

#include <linux/types.h>

int lunar_coord_soft_add(void);
/* Sets ONLINE of lunar_test_usb and sends power_supply_changed(). */
void lunar_coord_soft_usb(int online);
/* 0, 1: ONLINE; 2: unregister without an event; 3: register again, offline. */
int lunar_coord_soft_wls(int cmd);
/* Sets STATUS of lunar_test_bat (POWER_SUPPLY_STATUS_*) and sends a change. */
void lunar_coord_soft_bat(int status);
/* get_property calls made from core/state's power_supply notifier. */
u64 lunar_coord_soft_queries(void);

#endif /* LUNAR_TESTS_CORE_COORD_COORD_SOFT_H */

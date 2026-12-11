/* SPDX-License-Identifier: GPL-2.0 */

#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_SRCU_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_SRCU_H

#include <linux/srcu.h>

extern struct srcu_struct bg_callbacks;
extern struct srcu_struct mc_callbacks;

#endif

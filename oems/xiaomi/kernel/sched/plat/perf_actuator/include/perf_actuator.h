/* SPDX-License-Identifier: GPL-2.0 */
/* Exports of perf_actuator: register and unregister the handler that the
 * /dev/xr_perf_actuator or /dev/xr_fbt ioctl dispatches a command to.
 */
#ifndef LUNAR_XIAOMI_PERF_ACTUATOR_H
#define LUNAR_XIAOMI_PERF_ACTUATOR_H
#include <linux/types.h>

/* These typedef spellings are part of the gendwarfksyms ABI. */
typedef int (*PERF_ACTUATOR_FUNC)(void __user *);
typedef int (*XR_FBT_FUNC)(void __user *);
int register_perf_actuator(unsigned int cmd, PERF_ACTUATOR_FUNC func);
int unregister_perf_actuator(unsigned int cmd);
int register_xr_fbt(unsigned int cmd, XR_FBT_FUNC func);
int unregister_xr_fbt(unsigned int cmd);
#endif

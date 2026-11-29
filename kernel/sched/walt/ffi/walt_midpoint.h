/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_MIDPOINT_FFI_H
#define _WALT_MIDPOINT_FFI_H

#include <linux/cpufreq.h>
#include <linux/moduleparam.h>
#include <linux/pm_qos.h>
#include <linux/workqueue.h>

typedef u32 (*walt_hw_read_t)(void);
u32 walt_read_hw_project(walt_hw_read_t read_project);
void midpoint_qos_remove_work(struct work_struct *work);
void walt_remove_midpoint_rust(struct work_struct *work);
void walt_init_qos_work(struct delayed_work *work, work_func_t run);
bool walt_schedule_qos_work(struct delayed_work *work, unsigned long delay);

#endif

/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_MIDPOINT_H
#define LUNAR_SCHED_WALT_MIDPOINT_H

#include <linux/cpufreq.h>
#include <linux/moduleparam.h>
#include <linux/pm_qos.h>
#include <linux/workqueue.h>

typedef u32 (*walt_hw_read_t)(void);
u32 walt_read_hw_project(walt_hw_read_t read_project);
void midpoint_qos_remove_work(struct work_struct *work);
void midpoint_qos_remove_work_rust(struct work_struct *work);

#endif

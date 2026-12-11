/* SPDX-License-Identifier: GPL-2.0 */
/* The vendor hook bridge of proc_exit (#[lunar::hook], generated glue). */
#ifndef LUNAR_OEMS_XIAOMI_SCHED_PROC_EXIT_MMPUT_H
#define LUNAR_OEMS_XIAOMI_SCHED_PROC_EXIT_MMPUT_H

#include <linux/sched.h>
#include <trace/hooks/sched.h>

struct mm_struct;

void proc_exit_mmput(void *data, struct mm_struct *mm);

#endif

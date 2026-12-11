// SPDX-License-Identifier: GPL-2.0-only
/*
 * Copyright (c) 2020-2021, The Linux Foundation. All rights reserved.
 * Copyright (c) 2022-2024, Qualcomm Innovation Center, Inc. All rights reserved.
 */

/*
 * The RT placement is in Rust (rt.rs). This file keeps the C definition and
 * export of walt_rt_energy_aware_wake_cpu(), which calls the Rust body: the
 * export CRC is computed from the debug information of the definition in the
 * exporting unit, so the definition, its parameter names and the includes
 * stay as they were.
 */

#include <linux/android_kabi.h>
#include <trace/hooks/sched.h>

#include "walt.h"
#include "trace.h"

void walt_rt_energy_aware_wake_cpu(struct task_struct *task, struct cpumask *lowest_mask,
				    int ret, int *best_cpu)
{
	walt_rt_energy_aware_wake_cpu_rust(task, lowest_mask, ret, best_cpu);
}
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
EXPORT_SYMBOL_GPL(walt_rt_energy_aware_wake_cpu);
#endif

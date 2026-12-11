// SPDX-License-Identifier: GPL-2.0-only
/*
 * Copyright (c) 2020-2021, The Linux Foundation. All rights reserved.
 * Copyright (c) Qualcomm Technologies, Inc. and/or its subsidiaries.
 */

/*
 * CFS task placement and the MVP queue are in Rust (cfs.rs, mvp.rs). This
 * file keeps what has to stay a C definition: the migration margins, which
 * the Xiaomi layer re-exports, and cpu_util_without(), which calls the Rust
 * body. An export's CRC is computed from the debug information of the
 * definition in the exporting unit, so these definitions, their parameter
 * names and the includes stay as they were.
 */

#include <linux/seq_file.h>
#include <trace/hooks/sched.h>
#include <trace/hooks/binder.h>

#include "walt.h"
#include "trace.h"
#include "walt_lunar_boost.h"
#include "drivers/android/binder_internal.h"
#include "drivers/android/binder_trace.h"

DECLARE_PER_CPU(unsigned long, gov_last_util);

/* Migration margins */
unsigned int sched_capacity_margin_up[ANDROID_CGROUPS][MAX_CLUSTERS] = {
			/* ~5% margin */
			{[0 ... MAX_CLUSTERS-1] = 1078},
			{[0 ... MAX_CLUSTERS-1] = 1078},
			{[0 ... MAX_CLUSTERS-1] = 1078},
			{[0 ... MAX_CLUSTERS-1] = 1078}

};
unsigned int sched_capacity_margin_down[ANDROID_CGROUPS][MAX_CLUSTERS] = {
			/* ~15% margin */
			{[0 ... MAX_CLUSTERS-1] = 1205},
			{[0 ... MAX_CLUSTERS-1] = 1205},
			{[0 ... MAX_CLUSTERS-1] = 1205},
			{[0 ... MAX_CLUSTERS-1] = 1205}
};

/*
 * cpu_util_without: compute cpu utilization without any contributions from *p
 * @cpu: the CPU which utilization is requested
 * @p: the task which utilization should be discounted
 *
 * The utilization of a CPU is defined by the utilization of tasks currently
 * enqueued on that CPU as well as tasks which are currently sleeping after an
 * execution on that CPU.
 *
 * This method returns the utilization of the specified CPU by discounting the
 * utilization of the specified task, whenever the task is currently
 * contributing to the CPU utilization.
 */
unsigned long cpu_util_without(int cpu, struct task_struct *p)
{
	return cpu_util_without_rust(cpu, p);
}
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
EXPORT_SYMBOL_GPL(cpu_util_without);
#endif

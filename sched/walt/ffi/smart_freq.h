/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_SMART_FREQ_H
#define LUNAR_SCHED_WALT_SMART_FREQ_H

#include <linux/types.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

/* The values that smart freq uses where bindgen cannot evaluate the macro. */
enum walt_smart_freq_abi {
	WALT_SF_FREQ_MAX = FREQ_QOS_MAX_DEFAULT_VALUE,
	WALT_SF_IPC_PARTICIPATION = IPC_PARTICIPATION,
	WALT_SF_SYNC_FREQ_CAP = WALT_FEAT_SYNC_FREQ_CAP_BIT,
};

void rust_do_trace_ipc_freq(int id, int cpu, int index, unsigned int freq,
			    u64 time, u64 deactivate_ns, int curr_cpu,
			    unsigned long ipc_cnt);
void rust_do_trace_sched_freq_uncap(int id, int nr_big, u32 wakeup_ctr_sum,
				    u32 reasons, u32 cluster_active_reason,
				    unsigned long max_cap, int max_reason);

#ifndef __BINDGEN__
#include <linux/arch_topology.h>

#include "../trace.h"

LUNAR_RUST_HELPER struct walt_sched_cluster *walt_sf_cpu_cluster(int cpu)
{
	return cpu_cluster(cpu);
}

LUNAR_RUST_HELPER u64 walt_sf_util(int cpu)
{
	return per_cpu(walt_rq, cpu).util;
}

LUNAR_RUST_HELPER u64 walt_sf_lrb_start(int cpu)
{
	return per_cpu(walt_rq, cpu).lrb_pipeline_start_time;
}

LUNAR_RUST_HELPER unsigned int walt_sf_ipc_level(int cpu)
{
	return per_cpu(ipc_level, cpu);
}

LUNAR_RUST_HELPER u64 walt_sf_last_ipc_update(int cpu)
{
	return per_cpu(last_ipc_update, cpu);
}

LUNAR_RUST_HELPER void walt_sf_set_tickless(int cpu, bool tickless)
{
	per_cpu(tickless_mode, cpu) = tickless;
}

LUNAR_RUST_HELPER u64 walt_sf_ipc_deactivate_ns(int cpu)
{
	return per_cpu(ipc_deactivate_ns, cpu);
}

LUNAR_RUST_HELPER unsigned long walt_sf_ipc_cnt(int cpu)
{
	return per_cpu(ipc_cnt, cpu);
}

LUNAR_RUST_HELPER unsigned long walt_sf_cpu_capacity(int cpu)
{
	return arch_scale_cpu_capacity(cpu);
}

/* cpufreq smart freq does not call get_util for the CPU: no rq lock needed. */
LUNAR_RUST_HELPER void walt_sf_run_callback(int cpu)
{
	waltgov_run_callback(cpu_rq(cpu), WALT_CPUFREQ_SMART_FREQ_BIT);
}
#endif

#endif

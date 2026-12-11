/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_AVG_H
#define LUNAR_SCHED_WALT_AVG_H

#include <lunar/rust/helper.h>

#include "../walt.h"

extern struct sched_avg_stats stats[WALT_NR_CPUS];
extern unsigned int cstats_util_pct[MAX_CLUSTERS];

enum walt_avg_abi {
	WALT_AVG_RQ_LOCK = offsetof(struct rq, __lock),
	WALT_AVG_RQ_CPU = offsetof(struct rq, cpu),
	WALT_AVG_RQ_NR = offsetof(struct rq, nr_running),
	WALT_AVG_LEGACY_REASONS = LEGACY_SMART_FREQ,
};

struct sched_avg_stats *lunar_rust_export_sched_get_nr_running_avg(void);
int lunar_rust_export_sched_lpm_disallowed_time(int cpu, u64 *timeout);
unsigned int
sched_get_cluster_util_pct_rust(struct walt_sched_cluster *cluster);
unsigned int sched_get_cpu_util_pct_rust(int cpu);
void sched_update_hyst_times_rust(void);
int sched_busy_hyst_handler_rust(const struct ctl_table *table, int write,
				 void __user *buffer, size_t *lenp,
				 loff_t *ppos);
void update_smart_freq_legacy_reason_hyst_time_rust(
	struct walt_sched_cluster *cluster);

void rust_do_trace_sched_get_nr_running_avg(int cpu, int nr, int nr_misfit,
					    int nr_max, int nr_scaled,
					    int nr_giant, bool boost);
void rust_do_trace_sched_busy_hyst_time(int cpu, u64 hyst, unsigned long nr,
					unsigned long util, u64 busy_hyst,
					u64 coloc_hyst, u64 util_hyst,
					u64 legacy_hyst);

#ifndef __BINDGEN__
#include <lunar/rust/export.h>

#include "../trace.h"

LUNAR_RUST_HELPER void walt_avg_clock_backwards(int cpu, u64 now, u64 last,
						int last_cpu)
{
	printk_deferred(
		"WALT-BUG CPU%d; curr_time=%llu(0x%llx) is lesser than per_cpu_last_time=%llu(0x%llx) last_time_cpu=%d",
		cpu, now, now, last, last, last_cpu);
	WALT_PANIC(1);
}
#endif

#endif

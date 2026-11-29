/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_AVG_FFI_H
#define _WALT_AVG_FFI_H

#include "../walt.h"

extern struct sched_avg_stats stats[WALT_NR_CPUS];
extern unsigned int cstats_util_pct[MAX_CLUSTERS];
DECLARE_PER_CPU(spinlock_t, walt_avg_lock);

enum walt_avg_abi {
	WALT_AVG_RQ_LOCK = offsetof(struct rq, __lock),
	WALT_AVG_RQ_CPU = offsetof(struct rq, cpu),
	WALT_AVG_RQ_NR = offsetof(struct rq, nr_running),
	WALT_AVG_LEGACY_REASONS = LEGACY_SMART_FREQ,
};

struct sched_avg_stats *lunar_rust_export_sched_get_nr_running_avg(void);
int lunar_rust_export_sched_lpm_disallowed_time(int cpu, u64 *timeout);
unsigned int walt_avg_cluster_util_rust(struct walt_sched_cluster *cluster);
unsigned int walt_avg_cpu_util_rust(int cpu);
void walt_avg_update_hyst_rust(void);
int walt_avg_busy_hyst_rust(const struct ctl_table *table, int write,
			    void __user *buffer, size_t *lenp, loff_t *ppos);
void walt_avg_legacy_hyst_rust(struct walt_sched_cluster *cluster);

void rust_do_trace_sched_get_nr_running_avg(int cpu, int nr, int nr_misfit,
					    int nr_max, int nr_scaled,
					    int nr_giant, bool boost);
void rust_do_trace_sched_busy_hyst_time(int cpu, u64 hyst, unsigned long nr,
					unsigned long util, u64 busy_hyst,
					u64 coloc_hyst, u64 util_hyst,
					u64 legacy_hyst);
void walt_avg_clock_backwards(int cpu, u64 now, u64 last, int last_cpu);
unsigned long walt_avg_spin_lock(spinlock_t *lock);
void walt_avg_spin_unlock(spinlock_t *lock, unsigned long flags);
unsigned long walt_avg_raw_spin_lock(raw_spinlock_t *lock);
void walt_avg_raw_spin_unlock(raw_spinlock_t *lock, unsigned long flags);

#ifndef __BINDGEN__
#include <linux/lunar_rust_export.h>

#include "../trace.h"

static inline void walt_avg_clock_warning(int cpu, u64 now, u64 last,
					  int last_cpu)
{
	printk_deferred(
		"WALT-BUG CPU%d; curr_time=%llu(0x%llx) is lesser than per_cpu_last_time=%llu(0x%llx) last_time_cpu=%d",
		cpu, now, now, last, last, last_cpu);
	WALT_PANIC(1);
}

static inline unsigned long walt_avg_c_spin_lock(spinlock_t *lock)
{
	unsigned long flags;

	spin_lock_irqsave(lock, flags);
	return flags;
}

static inline unsigned long walt_avg_c_raw_spin_lock(raw_spinlock_t *lock)
{
	unsigned long flags;

	raw_spin_lock_irqsave(lock, flags);
	return flags;
}
#endif

#endif

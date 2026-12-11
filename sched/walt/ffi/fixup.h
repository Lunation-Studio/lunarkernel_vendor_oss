/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_FIXUP_H
#define LUNAR_SCHED_WALT_FIXUP_H

#include <linux/delay.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_fixup_abi {
	WALT_FIXUP_RQ_CLOCK = offsetof(struct rq, clock),
	WALT_FIXUP_PIPELINE_LOW_LATENCY = WALT_LOW_LATENCY_BIT_MASK,
};

typedef void (*walt_max_freq_probe_t)(void *, struct cpufreq_policy *,
				      unsigned int *);
typedef void (*walt_capacity_probe_t)(void *, unsigned long *, int);
typedef void (*walt_yield_probe_t)(void *, long *);

extern unsigned int total_yield_cnt;
extern unsigned int total_sleep_cnt;

bool is_sched_lib_task(void);
void android_rvh_show_max_freq_rust(void *unused, struct cpufreq_policy *policy,
				    unsigned int *max_freq);
void android_rvh_cpu_capacity_show_rust(void *unused, unsigned long *capacity,
					int cpu);
void android_rvh_show_max_freq(void *unused, struct cpufreq_policy *policy,
			       unsigned int *max_freq);
void android_rvh_cpu_capacity_show(void *unused, unsigned long *capacity,
				   int cpu);
void walt_do_sched_yield_before(void *unused, long *skip);
void rust_do_trace_walt_account_yields(u64 wc, u64 start_ts, u8 window_cnt,
				       unsigned int yields, unsigned int wake,
				       unsigned int sleeps, unsigned int sleep);

#ifndef __BINDGEN__
/* trace.h leaves TRACE_INCLUDE_PATH defined; these hook headers redefine it. */
#undef TRACE_INCLUDE_PATH
#include <trace/hooks/cpufreq.h>
#include <trace/hooks/sched.h>
#include <trace/hooks/topology.h>

#include <lunar/rust/export.h>

#include "../trace.h"

LUNAR_RUST_HELPER int walt_register_max_freq(walt_max_freq_probe_t probe)
{
	return register_trace_android_rvh_show_max_freq(probe, NULL);
}

LUNAR_RUST_HELPER int walt_register_capacity(walt_capacity_probe_t probe)
{
	return register_trace_android_rvh_cpu_capacity_show(probe, NULL);
}

LUNAR_RUST_HELPER int walt_register_before_yield(walt_yield_probe_t probe)
{
	return register_trace_android_rvh_before_do_sched_yield(probe, NULL);
}

LUNAR_RUST_HELPER void *walt_vendor_task(struct task_struct *task)
{
	return android_task_vendor_data(task);
}

LUNAR_RUST_HELPER bool walt_task_is_fair(struct task_struct *task)
{
	return walt_fair_task(task);
}

LUNAR_RUST_HELPER struct rq *walt_rq_of(struct task_struct *task)
{
	return task_rq(task);
}

LUNAR_RUST_HELPER void walt_lock_yield_rq(struct rq *rq, struct rq_flags *flags)
{
	rq_lock_irqsave(rq, flags);
}

LUNAR_RUST_HELPER void walt_unlock_yield_rq(struct rq *rq,
					    struct rq_flags *flags)
{
	rq_unlock_irqrestore(rq, flags);
}

LUNAR_RUST_HELPER bool walt_high_util(unsigned long threshold)
{
	return any_large_above_util_threshold(threshold);
}

LUNAR_RUST_HELPER bool walt_pipeline_cpu(int cpu)
{
	return cpumask_test_cpu(cpu, &cpus_for_pipeline);
}
#endif

#endif

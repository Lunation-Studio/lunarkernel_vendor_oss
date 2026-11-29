/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_FIXUP_FFI_H
#define _WALT_FIXUP_FFI_H

#include <linux/delay.h>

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
void walt_show_max_freq_rust(void *unused, struct cpufreq_policy *policy,
			     unsigned int *max_freq);
void walt_cpu_capacity_show_rust(void *unused, unsigned long *capacity,
				 int cpu);
void android_rvh_show_max_freq(void *unused, struct cpufreq_policy *policy,
			       unsigned int *max_freq);
void android_rvh_cpu_capacity_show(void *unused, unsigned long *capacity,
				   int cpu);
void walt_do_sched_yield_before(void *unused, long *skip);
int walt_register_max_freq(walt_max_freq_probe_t probe);
int walt_register_capacity(walt_capacity_probe_t probe);
int walt_register_before_yield(walt_yield_probe_t probe);
void *walt_vendor_task(struct task_struct *task);
bool walt_task_is_fair(struct task_struct *task);
struct rq *walt_rq_of(struct task_struct *task);
void walt_lock_yield_rq(struct rq *rq, struct rq_flags *flags);
void walt_unlock_yield_rq(struct rq *rq, struct rq_flags *flags);
bool walt_high_util(unsigned long threshold);
bool walt_pipeline_cpu(int cpu);
int walt_yield_cpu(void);
void rust_do_trace_walt_account_yields(u64 wc, u64 start_ts, u8 window_cnt,
				       unsigned int yields, unsigned int wake,
				       unsigned int sleeps, unsigned int sleep);

#ifndef __BINDGEN__
#include <trace/hooks/cpufreq.h>
#include <trace/hooks/sched.h>
#include <trace/hooks/topology.h>

#include <linux/lunar_rust_export.h>

#include "../trace.h"

#define walt_c_pipeline_cpu(cpu) cpumask_test_cpu(cpu, &cpus_for_pipeline)
#endif

#endif

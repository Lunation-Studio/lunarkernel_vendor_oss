/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_CFS_H
#define LUNAR_SCHED_WALT_CFS_H

#include <linux/sched.h>
#include <lunar/layout.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_cfs_abi {
	WALT_CFS_TASK_WAKING = TASK_WAKING,
	WALT_CFS_LOW_LATENCY_MASK = WALT_LOW_LATENCY_BIT_MASK,
	WALT_CFS_BOOST_ON_BIG = SCHED_BOOST_ON_BIG,
	WALT_CFS_UCLAMP_BOOSTED = SOC_ENABLE_UCLAMP_BOOSTED_BIT,
	WALT_CFS_BOOST_TO_NEXT_CLUSTER = SOC_ENABLE_BOOST_TO_NEXT_CLUSTER_BIT,
	WALT_CFS_FT_BOOST_TO_ALL = SOC_ENABLE_FT_BOOST_TO_ALL,
	/* The SoC feature bit of the low-priority fit and the sync bias, BIT(12) in C. */
	WALT_CFS_LOW_PRIO_FIT = BIT(12),
	WALT_CFS_YIELD_THRESHOLD = MAX_YIELD_CNT_PER_TASK_THR,
	WALT_CFS_YIELD_CNT_MASK = YIELD_CNT_MASK,
	WALT_CFS_YIELD_WINDOWS = MIN_CONTIGUOUS_YIELDING_WINDOW,
	WALT_CFS_CAPACITY_SHIFT = SCHED_CAPACITY_SHIFT,
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
	WALT_CFS_OEM_CONTEXT_SIZE = sizeof(struct walt_oem_candidate_context),
	WALT_CFS_OEM_CONTEXT_ALIGN =
		__alignof__(struct walt_oem_candidate_context),
#else
	WALT_CFS_OEM_CONTEXT_SIZE = 0,
	WALT_CFS_OEM_CONTEXT_ALIGN = 1,
#endif
};

/* The scheduler's root and performance domains, which the energy estimate walks under RCU. */
enum walt_cfs_layout {
	LUNAR_FIELD(WALT_CFS_RQ_RD, rq, rd),
	LUNAR_FIELD(WALT_CFS_RD_PD, root_domain, pd),
	LUNAR_FIELD(WALT_CFS_PD_EM_PD, perf_domain, em_pd),
	LUNAR_FIELD(WALT_CFS_PD_NEXT, perf_domain, next),
};

void rust_do_trace_sched_find_best_target(struct task_struct *tsk,
					  unsigned long min_util, int start_cpu,
					  unsigned long candidates,
					  int most_spare_cap, int order_index,
					  int end_index, int skip,
					  int most_spare_rq_cpu,
					  unsigned int cpu_rq_runnable_cnt);
void rust_do_trace_sched_compute_energy(struct task_struct *p, int eval_cpu,
					unsigned long eval_energy,
					unsigned long prev_energy,
					unsigned long best_energy,
					unsigned long best_energy_cpu,
					struct compute_energy_output *o);
void rust_do_trace_sched_task_util(struct task_struct *p,
				   unsigned long candidates,
				   int best_energy_cpu, bool sync,
				   int need_idle, int fastpath, u64 start_t,
				   bool uclamp_boosted, int start_cpu,
				   int yield_cnt);

#ifndef __BINDGEN__
/* C `(wake_flags & WF_SYNC) && !(current->flags & PF_EXITING)`. */
LUNAR_RUST_HELPER bool walt_cfs_sync(int wake_flags)
{
	return (wake_flags & WF_SYNC) && !(current->flags & PF_EXITING);
}

/* The waker's half of wake_to_idle(): `current`'s wake_up_idle. */
LUNAR_RUST_HELPER bool walt_cfs_current_wake_up_idle(void)
{
	struct walt_task_struct *cur_wts =
		(struct walt_task_struct *)android_task_vendor_data(current);

	return cur_wts->wake_up_idle;
}

LUNAR_RUST_HELPER bool walt_cfs_task_fits_capacity(struct task_struct *p,
						   int cpu)
{
	return task_fits_capacity(p, cpu);
}

LUNAR_RUST_HELPER int walt_cfs_task_boost_policy(struct task_struct *p)
{
	return task_boost_policy(p);
}

LUNAR_RUST_HELPER bool walt_cfs_task_sched_boost(struct task_struct *p)
{
	return task_sched_boost(p);
}

LUNAR_RUST_HELPER int walt_cfs_packing_cpu(int start_cpu, struct task_struct *p)
{
	return walt_find_and_choose_cluster_packing_cpu(start_cpu, p);
}

/* The OEM hooks exist only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls these only then. */
LUNAR_RUST_HELPER void walt_cfs_oem_select(struct task_struct *p, int prev_cpu,
					   int sd_flag, int wake_flags,
					   int *target_cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_select_task_rq_fair(p, prev_cpu, sd_flag, wake_flags,
					     target_cpu);
}

LUNAR_RUST_HELPER void walt_cfs_oem_wake_idle(struct task_struct *p,
					      bool *need_idle)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_adjust_wake_idle(p, need_idle);
}

LUNAR_RUST_HELPER bool walt_cfs_oem_prefers_cpu(struct task_struct *p, int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_task_prefers_cpu(p, cpu);
	return true;
}

LUNAR_RUST_HELPER void walt_cfs_oem_preferred_cpus(struct task_struct *p,
						   struct cpumask *mask)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_task_preferred_cpus(p, mask);
}

LUNAR_RUST_HELPER int walt_cfs_oem_exclusive_cpu(struct task_struct *p)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_select_exclusive_cpu(p);
	return -1;
}

LUNAR_RUST_HELPER int walt_cfs_oem_dedicated_cpu(struct task_struct *p)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_select_dedicated_cpu(p);
	return -1;
}

LUNAR_RUST_HELPER bool walt_cfs_oem_dedicated_task(struct task_struct *p)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_dedicated_task(p);
	return false;
}

LUNAR_RUST_HELPER bool walt_cfs_oem_skip_pipeline(void)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_skip_pipeline_placement();
	return false;
}

LUNAR_RUST_HELPER int walt_cfs_oem_busy_pipeline_cpu(int prev_cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_busy_pipeline_cpu(prev_cpu);
	return prev_cpu;
}

LUNAR_RUST_HELPER bool walt_cfs_oem_storage_boost_disabled(void)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_storage_boost_disabled();
	return false;
}

LUNAR_RUST_HELPER void
walt_cfs_oem_trace_range(struct task_struct *p, int *order_index,
			 int *end_index, bool *energy_eval, bool *handled)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_trace_fair_cluster_range(p, order_index, end_index,
						  energy_eval, handled);
}

LUNAR_RUST_HELPER void walt_cfs_oem_adjust_range(struct task_struct *p,
						 int *order_index,
						 int *end_index,
						 int nr_clusters, bool *handled,
						 bool *energy_eval)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_adjust_cluster_range(p, order_index, end_index,
					      nr_clusters, handled,
					      energy_eval);
}

/* The context is a zeroed struct walt_oem_candidate_context that does not move. */
LUNAR_RUST_HELPER const struct cpumask *
walt_cfs_oem_init_search(struct task_struct *p, void *context, int start_cpu,
			 int order_index, int end_index, unsigned long min_util)
{
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
	return walt_oem_init_fair_search(p, context, start_cpu, order_index,
					 end_index, min_util);
#else
	return NULL;
#endif
}

LUNAR_RUST_HELPER void walt_cfs_oem_trace_fastpath(struct task_struct *p,
						   int start_cpu, int *new_cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_trace_select_cpu_fastpath(p, start_cpu, new_cpu);
}

LUNAR_RUST_HELPER bool walt_cfs_oem_excluded_cpus(struct cpumask *mask)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_fair_excluded_cpus(mask);
	return false;
}

LUNAR_RUST_HELPER int walt_cfs_oem_fastpath(struct task_struct *p,
					    void *context)
{
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
	return walt_oem_fair_fastpath(p, context);
#else
	return -1;
#endif
}

LUNAR_RUST_HELPER void walt_cfs_oem_trace_select(struct task_struct *p,
						 int chosen_cpu,
						 const void *context)
{
#if IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
	walt_oem_trace_select_cpu(p, chosen_cpu, context);
#endif
}

LUNAR_RUST_HELPER bool walt_cfs_oem_skip_candidate(struct task_struct *p,
						   int cpu, bool *skip)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_skip_fair_candidate(p, cpu, skip);
	return false;
}

LUNAR_RUST_HELPER void
walt_cfs_oem_prefer_candidates(struct task_struct *p,
			       struct cpumask *candidates,
			       struct cpumask *preferred)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_prefer_candidates(p, candidates, preferred);
}

LUNAR_RUST_HELPER bool walt_cfs_oem_replace_halted_prev(int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_replace_halted_prev(cpu);
	return false;
}

LUNAR_RUST_HELPER unsigned long
walt_cfs_oem_begin_trace(const struct cpumask *mask)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_begin_placement_trace(mask);
	return 0;
}

LUNAR_RUST_HELPER void walt_cfs_oem_end_trace(unsigned long saved)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_end_placement_trace(saved);
}
#endif

#endif

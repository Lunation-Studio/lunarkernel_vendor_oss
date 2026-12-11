/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_RT_H
#define LUNAR_SCHED_WALT_RT_H

#include <linux/cpuidle.h>
#include <linux/sched.h>
#include <lunar/layout.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_rt_abi {
	WALT_RT_SD_BALANCE_WAKE = SD_BALANCE_WAKE,
	WALT_RT_SD_BALANCE_FORK = SD_BALANCE_FORK,
	WALT_RT_WF_SYNC = WF_SYNC,
	WALT_RT_SCHED_FIFO = SCHED_FIFO,
	WALT_RT_SILVER_RT_SPREAD = SOC_ENABLE_SILVER_RT_SPREAD_BIT,
	WALT_RT_LOW_LATENCY_MASK = WALT_LOW_LATENCY_BIT_MASK,
	WALT_RT_FULL_THROTTLE_BOOST = FULL_THROTTLE_BOOST,
	WALT_RT_BOOST_ON_BIG = SCHED_BOOST_ON_BIG,
	WALT_RT_MSEC_TO_NSEC = MSEC_TO_NSEC,
	WALT_RT_TASK_SIZE = sizeof(struct task_struct),
};

/* The fields that the RT placement reads in its loops over CPUs. */
enum walt_rt_layout {
	LUNAR_FIELD(WALT_RT_RQ_CURR, rq, curr),
	LUNAR_FIELD(WALT_RT_RQ_STOP, rq, stop),
	LUNAR_FIELD(WALT_RT_RQ_CLOCK_TASK, rq, clock_task),
	LUNAR_FIELD(WALT_RT_RQ_RT_NR_RUNNING, rq, rt.rt_nr_running),
	LUNAR_FIELD(WALT_RT_RQ_RT_PRIO_CURR, rq, rt.highest_prio.curr),
	LUNAR_FIELD(WALT_RT_RQ_RT_PRIO_NEXT, rq, rt.highest_prio.next),
	LUNAR_FIELD(WALT_RT_RQ_UTIL_AVG, rq, cfs.avg.util_avg),
#ifdef CONFIG_CPU_IDLE
	LUNAR_FIELD(WALT_RT_RQ_IDLE_STATE, rq, idle_state),
#endif
	LUNAR_FIELD(WALT_RT_IDLE_EXIT_LATENCY, cpuidle_state, exit_latency),
	LUNAR_FIELD(WALT_RT_TASK_PRIO, task_struct, prio),
	LUNAR_FIELD(WALT_RT_TASK_POLICY, task_struct, policy),
};

bool walt_rt_task_fits_capacity(struct task_struct *p, int cpu);
bool walt_rt_task_fits_capacity_rust(struct task_struct *p, int cpu);

void rust_do_trace_sched_cpu_util(int cpu, struct cpumask *lowest_mask);
void rust_do_trace_sched_select_task_rt(struct task_struct *p, int fastpath,
					int new_cpu,
					struct cpumask *lowest_mask);
void rust_do_trace_sched_rt_find_lowest_rq(struct task_struct *p, int fastpath,
					   int best_cpu,
					   struct cpumask *lowest_mask);

#ifndef __BINDGEN__
#include "../trace.h"

/*
 * C cpupri_find_fitness() with walt_rt_task_fits_capacity(), as
 * walt_select_task_rq_rt() called it.
 */
LUNAR_RUST_HELPER int walt_rt_find_fitness(struct task_struct *task,
					   struct cpumask *lowest_mask)
{
	return cpupri_find_fitness(&task_rq(task)->rd->cpupri, task, task,
				   lowest_mask, walt_rt_task_fits_capacity);
}

LUNAR_RUST_HELPER int walt_rt_packing_cpu(struct task_struct *task)
{
	return walt_find_and_choose_cluster_packing_cpu(0, task);
}

LUNAR_RUST_HELPER bool walt_rt_busy_with_softirqs(int cpu)
{
	return cpu_busy_with_softirqs(cpu);
}

/* rq_clock_task(this_rq()), from the sched_switch probe under the rq lock. */
LUNAR_RUST_HELPER u64 walt_rt_clock_task(void)
{
	return rq_clock_task(this_rq());
}

/* The report of an RT task that ran too long, from the scheduler tick. */
LUNAR_RUST_HELPER void walt_rt_long_running_report(struct rq *rq,
						   struct task_struct *curr,
						   unsigned int cpu)
{
	printk_deferred(
		"RT task %s (%d) runtime > %u now=%llu task arrival time=%llu runtime=%llu\n",
		curr->comm, curr->pid,
		sysctl_sched_long_running_rt_task_ms * MSEC_TO_NSEC,
		rq->clock_task, per_cpu(rt_task_arrival_time, cpu),
		rq->clock_task - per_cpu(rt_task_arrival_time, cpu));
	/* checkpatch: allow AVOID_BUG: the check panics by design, as walt_rt.c did */
	BUG();
}

/* The OEM hooks exist only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls these only then. */
LUNAR_RUST_HELPER bool walt_rt_oem_range(struct task_struct *task,
					 int *order_index, int *end_index,
					 int nr_clusters)
{
	bool handled = false, energy_eval = false;

	if (!IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return false;
	walt_oem_adjust_cluster_range(task, order_index, end_index, nr_clusters,
				      &handled, &energy_eval);
	return walt_oem_rt_relaxed(task);
}

LUNAR_RUST_HELPER void walt_rt_oem_prefer_clusters(struct task_struct *task,
						   struct cpumask *prefer_cpus,
						   int *order_index,
						   int *end_index)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_rt_prefer_clusters(task, prefer_cpus, order_index,
					    end_index);
}

LUNAR_RUST_HELPER void walt_rt_oem_trace_range(struct task_struct *task,
					       int *order_index, int *end_index)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_trace_rt_cluster_range(task, order_index, end_index,
						NULL, NULL);
}

LUNAR_RUST_HELPER bool walt_rt_oem_skip(struct task_struct *task, int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_skip_rt_candidate(task, cpu);
	return false;
}

LUNAR_RUST_HELPER bool walt_rt_oem_latency_sensitive(struct task_struct *curr)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_rt_latency_sensitive(curr);
	return false;
}

LUNAR_RUST_HELPER bool walt_rt_oem_excluded(struct task_struct *task,
					    struct cpumask *game_cpus)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_rt_excluded_cpus(task, game_cpus);
	return false;
}

LUNAR_RUST_HELPER bool walt_rt_oem_sync_cpu(struct task_struct *task, int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return !walt_oem_skip_rt_candidate(task, cpu) &&
		       !walt_oem_rt_skip_sync_cpu(task, cpu);
	return true;
}

LUNAR_RUST_HELPER bool walt_rt_oem_sync_rejected(struct task_struct *task,
						 int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_rt_sync_rejected(task, cpu);
	return false;
}

LUNAR_RUST_HELPER int walt_rt_oem_unhalted(struct task_struct *task)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_prefer_unhalted_cpu(task);
	return -1;
}

LUNAR_RUST_HELPER void walt_rt_oem_trace_preferred(struct task_struct *task,
						   struct cpumask *prefer_cpus)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) &&
	    trace_sched_select_task_rt_enabled())
		walt_oem_task_preferred_cpus(task, prefer_cpus);
}

/* The OEM part of walt_rt_task_fits_capacity(): whether it rejects the CPU. */
LUNAR_RUST_HELPER bool walt_rt_oem_capacity_reject(struct task_struct *p,
						   int cpu)
{
	return IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) &&
	       !walt_oem_task_prefers_cpu(p, cpu) &&
	       arch_scale_cpu_capacity(cpu) < walt_oem_task_min_capacity(p);
}
#endif

#endif

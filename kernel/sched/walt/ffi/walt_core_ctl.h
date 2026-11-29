/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_CORE_CTL_H
#define _WALT_CORE_CTL_H

#include <linux/cpu.h>
#include <linux/notifier.h>
#include <linux/sched/prio.h>

#include "../walt.h"

extern spinlock_t core_ctl_pending_lock;
extern bool core_ctl_pending;
extern struct task_struct *core_ctl_thread;
extern struct atomic_notifier_head core_ctl_notifier;
extern unsigned long temp_bitmap[BITS_TO_LONGS(WALT_NR_CPUS)];

#define WALT_CORE_CTL_PRIORITY (MAX_RT_PRIO - 1)

void sbt_ctl_check(u32 wakeup_ctr_sum);
void walt_core_ctl_spin_init(spinlock_t *lock);
void walt_core_ctl_pending_init(spinlock_t *lock);
int walt_core_ctl_cpu_disabled(unsigned int cpu);
void walt_core_ctl_task_state(long state);
void walt_core_ctl_set_busy(unsigned int flag, unsigned int value);
void walt_core_ctl_debug_select(unsigned int cpu, bool pause);
void walt_core_ctl_debug_adjust(unsigned int cpu, unsigned int active,
				unsigned int need);
void walt_core_ctl_debug_halt(const struct cpumask *cpus,
			      const struct cpumask *claims, bool pause,
			      bool partial);

void rust_do_trace_core_ctl_eval_need(unsigned int cpu, unsigned int last_need,
				      unsigned int new_need,
				      unsigned int active_cpus,
				      unsigned int adj_now,
				      unsigned int adj_possible,
				      unsigned int updated, s64 need_ts);
void rust_do_trace_core_ctl_notif_data(u32 nr_big, u32 ta_load, u32 *ta_util,
				       u32 *cur_cap);
void rust_do_trace_core_ctl_sbt(cpumask_t *sbt_cpus, bool prev_is_sbt,
				bool now_is_sbt, int prev_is_sbt_windows,
				int prime_big_tasks);
void rust_do_trace_core_ctl_set_boost(u32 refcount, s32 ret);
void rust_do_trace_core_ctl_update_nr_need(
	int cpu, int nr_need, int nr_misfit_need, int nrrun,
	unsigned int nrrun_cpu_min_misfit, int max_nr, int strict_nrrun,
	int nr_assist_need, int nr_misfit_assist_need, int nr_assist,
	int nr_busy, unsigned int assist_cpu_min_misfit);

#ifndef __BINDGEN__
#include <linux/lunar_rust_export.h>

#include "../trace.h"

#undef pr_fmt
#define pr_fmt(fmt) "core_ctl: " fmt

static inline int walt_core_ctl_c_cpu_disabled(unsigned int cpu)
{
	struct device *dev = get_cpu_device(cpu);

	return dev ? dev->offline_disabled : -ENODEV;
}

static inline void walt_core_ctl_c_debug_select(unsigned int cpu, bool pause)
{
	if (pause)
		pr_debug("Trying to pause CPU%u\n", cpu);
	else
		pr_debug("Trying to resume CPU%u\n", cpu);
}

static inline void walt_core_ctl_c_debug_adjust(unsigned int cpu,
						unsigned int active,
						unsigned int need)
{
	pr_debug("Trying to adjust group %u from %u to %u\n", cpu, active,
		 need);
}

static inline void walt_core_ctl_c_debug_halt(const struct cpumask *cpus,
					      const struct cpumask *claims,
					      bool pause, bool partial)
{
	if (pause && partial)
		pr_debug(
			"core_ctl pause failed cpus=%*pbl part_paused_by_us=%*pbl\n",
			cpumask_pr_args(cpus), cpumask_pr_args(claims));
	else if (pause)
		pr_debug(
			"core_ctl pause failed cpus=%*pbl paused_by_us=%*pbl\n",
			cpumask_pr_args(cpus), cpumask_pr_args(claims));
	else if (partial)
		pr_debug(
			"core_ctl resume failed cpus=%*pbl part_paused_by_us=%*pbl\n",
			cpumask_pr_args(cpus), cpumask_pr_args(claims));
	else
		pr_debug(
			"core_ctl resume failed cpus=%*pbl paused_by_us=%*pbl\n",
			cpumask_pr_args(cpus), cpumask_pr_args(claims));
}
#endif

#endif

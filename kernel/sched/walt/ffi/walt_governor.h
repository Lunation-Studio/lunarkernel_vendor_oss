/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_GOVERNOR_FFI_H
#define _WALT_GOVERNOR_FFI_H

#include <linux/irq_work.h>
#include <linux/kthread.h>

#include "../walt.h"

struct walt_gov_sample {
	unsigned long util;
	unsigned long max;
	int threshold;
	int factor;
};

struct walt_gov_oem_hooks {
	struct walt_gov_sample __percpu *samples;
	const int *load_key;
	const int *floor_key;
	const void *adjust_callback_slot;
};

void walt_gov_install_oem_hooks(const struct walt_gov_oem_hooks *hooks);

extern int cluster_zones_initialized[MAX_CLUSTERS];

void waltgov_update_freq(struct waltgov_callback *cb, u64 time,
			 unsigned int flags);
struct module *walt_gov_owner(void);
void walt_gov_init_locks(raw_spinlock_t *update, spinlock_t *targets,
			 /* Optional work mutex. */
			 struct mutex *work);
void walt_gov_destroy_mutex(struct mutex *lock);
bool walt_gov_uclamp_used(void);
unsigned long walt_gov_uclamp_min(int cpu);
unsigned long walt_gov_uclamp_max(int cpu);
bool walt_gov_partly_halted(int cpu);
bool walt_gov_cluster_partial(struct walt_sched_cluster *cluster);
bool walt_gov_state_one(void);
bool walt_gov_thermal(struct cpufreq_policy *policy);
bool walt_gov_first_cluster(int cpu);
bool walt_gov_last_cluster(int cpu);
void walt_gov_queue_irq(struct irq_work *work);
void walt_gov_install(int cpu, struct waltgov_callback *cb);
void walt_gov_remove(int cpu);
bool walt_gov_in_lrpb(struct walt_sched_cluster *cluster);
void walt_gov_rerun(int cpu);
void walt_gov_platform(unsigned long util, unsigned long max_freq,
		       unsigned long max, unsigned long *next,
		       struct cpufreq_policy *policy, bool *update,
		       unsigned int low, unsigned int high,
		       unsigned int reasons);
void walt_gov_bad_fast_switch(void);
void walt_gov_init_error(int error);
void walt_gov_thread_error(long error);
void walt_gov_priority_error(void);
void walt_gov_dump_header(void);
void walt_gov_dump_cpu(int cpu, u64 load_ws, u64 policy_ws);
void walt_gov_dump_end(unsigned long cpus, u64 current_ws, u64 last_ws);
void walt_gov_count_reasons(struct waltgov_policy *state);
void walt_gov_count_limits(struct cpufreq_policy *policy);
void rust_do_trace_waltgov_util_update(int cpu, unsigned long util,
				       unsigned long avg_cap,
				       unsigned long max_cap, unsigned long nl,
				       unsigned long pl, unsigned int rtgb,
				       unsigned int flags, int boost,
				       bool pl_on);
void rust_do_trace_waltgov_next_freq(struct cpufreq_policy *policy,
				     unsigned long util, unsigned long max,
				     unsigned int raw, unsigned int freq,
				     unsigned int cached_raw, bool need_update,
				     bool thermal, unsigned int driving_cpu,
				     unsigned int reason, unsigned int ipc_freq,
				     unsigned int final_freq);

enum walt_gov_abi {
	ABI_CPUFREQ_REASON_ADAPTIVE_HIGH_BIT = CPUFREQ_REASON_ADAPTIVE_HIGH_BIT,
	ABI_CPUFREQ_REASON_ADAPTIVE_LOW_BIT = CPUFREQ_REASON_ADAPTIVE_LOW_BIT,
	ABI_CPUFREQ_REASON_ADAPTIVE_LVL_1_BIT =
		CPUFREQ_REASON_ADAPTIVE_LVL_1_BIT,
	ABI_CPUFREQ_REASON_EARLY_DET_BIT = CPUFREQ_REASON_EARLY_DET_BIT,
	ABI_CPUFREQ_REASON_HIGH_PERF_CAP_BIT = CPUFREQ_REASON_HIGH_PERF_CAP_BIT,
	ABI_CPUFREQ_REASON_HISPEED_BIT = CPUFREQ_REASON_HISPEED_BIT,
	ABI_CPUFREQ_REASON_IPC_SMART_FREQ_BIT =
		CPUFREQ_REASON_IPC_SMART_FREQ_BIT,
	ABI_CPUFREQ_REASON_NWD_BIT = CPUFREQ_REASON_NWD_BIT,
	ABI_CPUFREQ_REASON_PARTIAL_HALT_CAP_BIT =
		CPUFREQ_REASON_PARTIAL_HALT_CAP_BIT,
	ABI_CPUFREQ_REASON_PL_BIT = CPUFREQ_REASON_PL_BIT,
	ABI_CPUFREQ_REASON_RTG_BOOST_BIT = CPUFREQ_REASON_RTG_BOOST_BIT,
	ABI_CPUFREQ_REASON_SMART_FREQ_BIT = CPUFREQ_REASON_SMART_FREQ_BIT,
	ABI_CPUFREQ_REASON_TRAILBLAZER_STATE_BIT =
		CPUFREQ_REASON_TRAILBLAZER_STATE_BIT,
	ABI_CPUFREQ_REASON_UCLAMP_BIT = CPUFREQ_REASON_UCLAMP_BIT,
	ABI_SOC_ENABLE_THERMAL_HALT_LOW_FREQ_BIT =
		SOC_ENABLE_THERMAL_HALT_LOW_FREQ_BIT,
	ABI_WALT_CPUFREQ_CONTINUE_BIT = WALT_CPUFREQ_CONTINUE_BIT,
	ABI_WALT_CPUFREQ_PL_BIT = WALT_CPUFREQ_PL_BIT,
	ABI_WALT_CPUFREQ_ROLLOVER_BIT = WALT_CPUFREQ_ROLLOVER_BIT,
	ABI_WALT_CPUFREQ_SMART_FREQ_BIT = WALT_CPUFREQ_SMART_FREQ_BIT,
	ABI_WALT_CPUFREQ_UCLAMP_BIT = WALT_CPUFREQ_UCLAMP_BIT,
	ABI_WALT_FEAT_TRAILBLAZER_BIT = WALT_FEAT_TRAILBLAZER_BIT,
	WALT_GOV_SCALE = SCHED_CAPACITY_SCALE,
	WALT_GOV_SMART_CAP = SMART_FREQ,
	WALT_GOV_HIGH_CAP = HIGH_PERF_CAP,
	WALT_GOV_PARTIAL_CAP = PARTIAL_HALT_CAP,
#ifdef CONFIG_UCLAMP_TASK
	WALT_GOV_RQ_UCLAMP_MIN = offsetof(struct rq, uclamp[UCLAMP_MIN].value),
	WALT_GOV_RQ_UCLAMP_MAX = offsetof(struct rq, uclamp[UCLAMP_MAX].value),
#endif
};

#ifndef __BINDGEN__
#include <linux/android_kabi.h>
#include <linux/lunar_rust_export.h>

#include "../sysctl_walt_stats.h"
#include "../trace.h"

static inline struct module *walt_gov_c_owner(void)
{
	return THIS_MODULE;
}

static inline void walt_gov_c_init_locks(raw_spinlock_t *update,
					 spinlock_t *targets,
					 struct mutex *work)
{
	if (update)
		raw_spin_lock_init(update);
	if (targets)
		spin_lock_init(targets);
	if (work)
		mutex_init(work);
}

static inline bool walt_gov_c_uclamp_used(void)
{
	return static_branch_likely(&sched_uclamp_used);
}

static inline unsigned long walt_gov_c_uclamp_min(int cpu)
{
	return uclamp_rq_get(cpu_rq(cpu), UCLAMP_MIN);
}

static inline unsigned long walt_gov_c_uclamp_max(int cpu)
{
	return uclamp_rq_get(cpu_rq(cpu), UCLAMP_MAX);
}

static inline bool walt_gov_c_partly_halted(int cpu)
{
	return cpumask_test_cpu(cpu, cpu_partial_halt_mask);
}

static inline bool
walt_gov_c_cluster_partial(struct walt_sched_cluster *cluster)
{
	return cpumask_intersects(&cluster->cpus, cpu_partial_halt_mask);
}

static inline bool walt_gov_c_thermal(struct cpufreq_policy *policy)
{
	return cpus_halted_by_client(policy->related_cpus, PAUSE_THERMAL);
}

static inline void walt_gov_c_rerun(int cpu)
{
	struct rq *rq = cpu_rq(cpu);
	unsigned long flags;

	raw_spin_lock_irqsave(&rq->__lock, flags);
	waltgov_run_callback(rq, WALT_CPUFREQ_BOOST_UPDATE_BIT);
	raw_spin_unlock_irqrestore(&rq->__lock, flags);
}

static inline void walt_gov_c_install(int cpu, struct waltgov_callback *cb)
{
	waltgov_add_callback(cpu, cb, waltgov_update_freq);
}

static inline void walt_gov_c_platform(unsigned long util,
				       unsigned long max_freq,
				       unsigned long max, unsigned long *next,
				       struct cpufreq_policy *policy,
				       bool *update, unsigned int low,
				       unsigned int high, unsigned int reasons)
{
	if (IS_ENABLED(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS))
		walt_oem_adjust_policy_frequency(NULL, util, max_freq, max,
						 next, policy, update, low,
						 high, reasons);
}

static inline void walt_gov_c_bad_fast_switch(void)
{
	/* checkpatch: allow AVOID_BUG: Preserve the governor's fast-switch invariant. */
	BUG();
}

static inline void walt_gov_c_init_error(int error)
{
	pr_err(KBUILD_MODNAME ": initialization failed (error %d)\n", error);
}

static inline void walt_gov_c_thread_error(long error)
{
	pr_err(KBUILD_MODNAME ": failed to create waltgov thread: %ld\n",
	       error);
}

static inline void walt_gov_c_priority_error(void)
{
	pr_warn(KBUILD_MODNAME
		": waltgov_kthread_create: failed to set SCHED_FIFO\n");
}

static inline void walt_gov_c_dump_header(void)
{
	printk_deferred(
		"============ WALT CPUFREQ DUMP START ==============\n");
}

static inline void walt_gov_c_dump_cpu(int cpu, u64 load_ws, u64 policy_ws)
{
	printk_deferred("cpu=%d walt_load->ws=%llu and policy->last_ws=%llu\n",
			cpu, load_ws, policy_ws);
}

static inline void walt_gov_c_dump_end(unsigned long cpus, u64 current_ws,
				       u64 last_ws)
{
	printk_deferred("============ WALT CPUFREQ DUMP END  ==============\n");
	/* checkpatch: allow AVOID_BUG: Keep the WALT backward-window diagnostic. */
	WALT_BUG(WALT_BUG_WALT, NULL,
		 "policy->related_cpus=0x%lx curr_ws=%llu < last_ws=%llu", cpus,
		 current_ws, last_ws);
}
#endif

#endif

/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_WALT_WALT_OEM_HOOKS_H
#define LUNAR_WALT_WALT_OEM_HOOKS_H

struct cgroup_subsys_state;
struct cpufreq_policy;
struct cpumask;
struct list_head;
struct mutex;
struct mutex_waiter;
struct rq;
struct sched_entity;
struct walt_oem_candidate_context;
struct task_struct;
struct walt_related_thread_group;
struct walt_sched_cluster;
struct walt_task_struct;

void walt_oem_publish_ops(void);
void walt_oem_reset_policy(void);
void walt_oem_register_sysctls(void);
int walt_oem_boot_midpoint_frequency(u32 *project);
struct cpufreq_policy *
walt_oem_wait_for_policy(struct walt_sched_cluster *cluster,
			 struct cpufreq_policy *policy);
void walt_oem_publish_governor(void);
void walt_oem_publish_core_ctl(void (*update)(void));
void walt_oem_publish_cpu_array(struct cpumask **array);
void walt_oem_resolve_providers(void);
void walt_oem_warn_missing_providers(void);
unsigned int walt_oem_adjust_frequency(const void *callback, unsigned long util,
				       unsigned int cpu, unsigned int freq,
				       struct cpufreq_policy *policy,
				       bool *need_update);

void walt_oem_trace_boost_cpu_load(unsigned int cpu, unsigned long *util,
				   unsigned int *flags, unsigned int *reasons);
void walt_oem_trace_floor_frequency(unsigned int *freq, int id,
				    unsigned int cpu, unsigned int *reasons);
/* Whether the adaptive frequency floors stay on a partially halted cluster. */
bool walt_oem_adaptive_on_partial_halt(void);

#if defined(WALT_INTERNAL) && IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
#define WALT_OEM_LINKAGE static
#else
#define WALT_OEM_LINKAGE extern
#define WALT_TASK_VENDOR_DATA_SIZE (sizeof(struct walt_task_struct))
#endif

WALT_OEM_LINKAGE void walt_oem_frame_schedule(void);
WALT_OEM_LINKAGE void walt_oem_mutex_waiter(struct mutex *lock,
					    struct mutex_waiter *waiter,
					    struct list_head *list,
					    bool *already_on_list);
WALT_OEM_LINKAGE int walt_oem_change_group(struct task_struct *p,
					   unsigned int group_id);
WALT_OEM_LINKAGE void walt_oem_task_dead(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_skip_rt_candidate(struct task_struct *p,
						 int cpu);
WALT_OEM_LINKAGE unsigned long
walt_oem_task_min_capacity(struct task_struct *p);
WALT_OEM_LINKAGE void walt_oem_task_preferred_cpus(struct task_struct *p,
						   struct cpumask *mask);
WALT_OEM_LINKAGE bool walt_oem_task_prefers_cpu(struct task_struct *p,
						unsigned int cpu);
WALT_OEM_LINKAGE bool walt_oem_can_migrate_task(struct task_struct *p,
						int src_cpu, int dst_cpu);
WALT_OEM_LINKAGE void walt_oem_adjust_cluster_range(struct task_struct *p,
						    int *order, int *end,
						    int nr_clusters,
						    bool *handled,
						    bool *energy_eval);
WALT_OEM_LINKAGE bool walt_oem_rt_relaxed(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_rt_latency_sensitive(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_rt_excluded_cpus(struct task_struct *p,
						struct cpumask *mask);
WALT_OEM_LINKAGE bool walt_oem_rt_skip_sync_cpu(struct task_struct *p, int cpu);
WALT_OEM_LINKAGE bool walt_oem_skip_migration_cpu(struct task_struct *p,
						  int cpu);
WALT_OEM_LINKAGE bool walt_oem_priority_task(struct task_struct *p);
WALT_OEM_LINKAGE int walt_oem_newidle_balance(struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_select_task_rq_fair(struct task_struct *p,
						   int prev_cpu, int sd_flag,
						   int wake_flags,
						   int *target_cpu);
WALT_OEM_LINKAGE void walt_oem_check_preempt_wakeup(
	struct rq *rq, struct task_struct *p, bool *preempt, bool *nopreempt,
	int wake_flags, struct sched_entity *se, struct sched_entity *pse);
WALT_OEM_LINKAGE void walt_oem_replace_next_task_fair(struct rq *rq,
						      struct task_struct **p,
						      bool *handled,
						      struct task_struct *prev);
WALT_OEM_LINKAGE void walt_oem_adjust_wake_idle(struct task_struct *p,
						bool *need_idle);
WALT_OEM_LINKAGE int walt_oem_select_exclusive_cpu(struct task_struct *p);
WALT_OEM_LINKAGE int walt_oem_select_dedicated_cpu(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_dedicated_task(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_fair_excluded_cpus(struct cpumask *mask);
WALT_OEM_LINKAGE const struct cpumask *walt_oem_init_fair_search(
	struct task_struct *p, struct walt_oem_candidate_context *context,
	int start_cpu, int order, int end, unsigned long min_util);
WALT_OEM_LINKAGE int
walt_oem_fair_fastpath(struct task_struct *p,
		       struct walt_oem_candidate_context *context);
WALT_OEM_LINKAGE bool walt_oem_skip_fair_candidate(struct task_struct *p,
						   int cpu, bool *skip);
WALT_OEM_LINKAGE void walt_oem_prefer_candidates(struct task_struct *p,
						 struct cpumask *candidates,
						 struct cpumask *preferred);
WALT_OEM_LINKAGE void walt_oem_rt_prefer_clusters(struct task_struct *p,
						  struct cpumask *preferred,
						  int *order, int *end);
WALT_OEM_LINKAGE void walt_oem_init_task(struct task_struct *p);
WALT_OEM_LINKAGE bool walt_oem_storage_boost_disabled(void);
WALT_OEM_LINKAGE bool walt_oem_skip_pipeline_placement(void);
WALT_OEM_LINKAGE int walt_oem_busy_pipeline_cpu(int prev_cpu);
WALT_OEM_LINKAGE bool walt_oem_replace_halted_prev(int cpu);
WALT_OEM_LINKAGE int walt_oem_task_priority(struct task_struct *p);
WALT_OEM_LINKAGE unsigned long
walt_oem_begin_placement_trace(const struct cpumask *mask);
WALT_OEM_LINKAGE void walt_oem_end_placement_trace(unsigned long saved);
WALT_OEM_LINKAGE unsigned long walt_oem_placement_trace_flags(void);
WALT_OEM_LINKAGE bool walt_oem_skip_balance_task(struct task_struct *p,
						 int src_cpu,
						 struct rq *dst_rq);
WALT_OEM_LINKAGE bool walt_oem_input_boost_select(unsigned int type,
						  unsigned int code);
WALT_OEM_LINKAGE void walt_oem_input_boost_reset(void);
WALT_OEM_LINKAGE unsigned int walt_oem_input_boost_freq(int cpu);
WALT_OEM_LINKAGE void walt_oem_input_boost_params(unsigned int *boost,
						  unsigned int *ms);
WALT_OEM_LINKAGE bool walt_oem_keep_group_on_attach(struct task_struct *p);
WALT_OEM_LINKAGE int walt_oem_cpu_waiting_on_io(struct rq *rq);
WALT_OEM_LINKAGE bool walt_oem_rt_sync_rejected(struct task_struct *p, int cpu);
WALT_OEM_LINKAGE int walt_oem_prefer_unhalted_cpu(struct task_struct *p);
WALT_OEM_LINKAGE void walt_oem_init_priority_task(struct task_struct *p);
WALT_OEM_LINKAGE void walt_oem_init_rq(int cpu);
WALT_OEM_LINKAGE void walt_oem_task_fork(struct task_struct *p);
WALT_OEM_LINKAGE void walt_oem_cgroup_online(struct cgroup_subsys_state *css);
WALT_OEM_LINKAGE void walt_oem_task_waking(struct task_struct *p);
WALT_OEM_LINKAGE void
walt_oem_enqueue_task_fair(struct rq *rq, struct task_struct *p, int flags);
WALT_OEM_LINKAGE void
walt_oem_dequeue_task_fair(struct rq *rq, struct task_struct *p, int flags);
WALT_OEM_LINKAGE void walt_oem_schedule_begin(struct task_struct *prev,
					      struct task_struct *next,
					      struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_schedule_end(struct task_struct *prev,
					    struct task_struct *next,
					    struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_tick_priority(struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_tick_placement(struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_tick_frequency(void);
WALT_OEM_LINKAGE bool walt_oem_force_load_sync(void);
WALT_OEM_LINKAGE void walt_oem_init_group_preference(u8 cpus);
WALT_OEM_LINKAGE void walt_oem_update_task_load(struct task_struct *p, int cpu,
						int running, u64 wallclock,
						u64 delta);
WALT_OEM_LINKAGE void walt_oem_update_frame_load(struct task_struct *p,
						 struct rq *rq,
						 unsigned int flags,
						 u64 wallclock, u64 irqtime,
						 int event);
WALT_OEM_LINKAGE int walt_oem_track_frame_load(void);
WALT_OEM_LINKAGE void walt_oem_window_changed(unsigned int window);
WALT_OEM_LINKAGE void walt_oem_adjust_policy_frequency(
	void *data, unsigned long util, unsigned long max_freq,
	unsigned long max, unsigned long *next_freq,
	struct cpufreq_policy *policy, bool *need_freq_update,
	unsigned int adaptive_low, unsigned int adaptive_high,
	unsigned int reasons);
WALT_OEM_LINKAGE u64 walt_oem_calibrate_cycles(u64 wallclock, int cpu,
					       u64 delta);
WALT_OEM_LINKAGE int walt_oem_packing_candidate(
	int cpu, int cluster, int clusters, const struct cpumask *mask,
	struct task_struct *task, unsigned long (*cpu_util_query)(int),
	unsigned long (*capacity_query)(int),
	unsigned long (*task_util_query)(struct task_struct *),
	unsigned long (*freq_capacity_query)(int));
WALT_OEM_LINKAGE void walt_oem_init_task_storage(struct walt_task_struct *wts);
WALT_OEM_LINKAGE bool
walt_oem_group_has_preferred_cpus(struct walt_related_thread_group *group);
WALT_OEM_LINKAGE void walt_oem_trace_fair_cluster_range(struct task_struct *p,
							int *order, int *end,
							bool *energy_eval,
							bool *handled);
WALT_OEM_LINKAGE void walt_oem_trace_rt_cluster_range(struct task_struct *p,
						      int *order, int *end,
						      bool *energy_eval,
						      bool *handled);
WALT_OEM_LINKAGE void walt_oem_trace_privilege_state(struct rq *rq,
						     bool *privilege_disable);
WALT_OEM_LINKAGE void walt_oem_trace_window_flags(int cpu, int *wflag);
WALT_OEM_LINKAGE void walt_oem_trace_active_balance(struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_trace_idle_balance_fit(struct task_struct *p,
						      struct rq *dst_rq,
						      bool *skip);
WALT_OEM_LINKAGE void walt_oem_trace_boost_runnable_tasks(struct rq *rq);
WALT_OEM_LINKAGE void walt_oem_trace_task_load_init(struct task_struct *p);
WALT_OEM_LINKAGE void walt_oem_trace_select_cpu_fastpath(struct task_struct *p,
							 int start_cpu,
							 int *new_cpu);
WALT_OEM_LINKAGE void walt_oem_trace_enqueue_priority(struct task_struct *p,
						      int *mvp_prio);
WALT_OEM_LINKAGE void
walt_oem_trace_select_cpu(struct task_struct *p, int chosen_cpu,
			  const struct walt_oem_candidate_context *context);

#undef WALT_OEM_LINKAGE

#if defined(WALT_INTERNAL) && IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)
#include <walt_oem_impl.h>
#endif

#endif

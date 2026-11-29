/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_SYSCTL_FFI_H
#define _WALT_SYSCTL_FFI_H

#include <linux/kmemleak.h>
#include <linux/sysctl.h>

#include "../walt.h"

extern unsigned int sysctl_input_boost_ms;
extern unsigned int sysctl_input_boost_freq[WALT_NR_CPUS];
extern unsigned int sysctl_sched_boost_on_input;

enum {
	WALT_SYSCTL_HZ = HZ,
	WALT_SYSCTL_SCALE = SCHED_FIXEDPOINT_SCALE,
	WALT_SYSCTL_PROCFS = WALT_LOW_LATENCY_PROCFS_BIT,
	WALT_SYSCTL_PIPELINE = WALT_LOW_LATENCY_PIPELINE_BIT,
	WALT_SYSCTL_BOOST_NONE = TASK_BOOST_NONE,
	WALT_SYSCTL_BOOST_END = TASK_BOOST_END,
};

enum {
	TASK_BEGIN = 0,
	WAKE_UP_IDLE,
	INIT_TASK_LOAD,
	GROUP_ID,
	PER_TASK_BOOST,
	PER_TASK_BOOST_PERIOD_MS,
	LOW_LATENCY,
	PIPELINE,
	LOAD_BOOST,
	REDUCE_AFFINITY,
	MPAM_PART_ID,
};

extern proc_handler sched_cgroup_updown_migrate_handler;
extern proc_handler sched_cluster_util_thres_pct_clust_handler;
extern proc_handler sched_cluster_util_thres_pct_handler;
extern proc_handler sched_freq_cap_handler;
extern proc_handler sched_idle_enough_clust_handler;
extern proc_handler sched_idle_enough_handler;
extern proc_handler sched_load_sync_handler;
extern proc_handler sched_pipeline_special_handler;
extern proc_handler sched_ravg_window_handler;
extern proc_handler sched_sibling_cluster_handler;
extern proc_handler sched_task_handler;
extern proc_handler sched_task_read_pid_handler;
extern proc_handler sched_updown_early_migrate_handler;
extern proc_handler sched_updown_migrate_handler;
extern proc_handler walt_features_handler;
extern proc_handler walt_frame_boundary_handler;
extern proc_handler walt_frame_rate_handler;
extern proc_handler walt_lib_name_handler;
extern proc_handler walt_proc_group_thresholds_handler;
extern proc_handler walt_proc_pipeline_cpus_handler;
extern proc_handler walt_proc_sbt_pause_handler;
extern proc_handler walt_proc_user_hint_handler;
extern proc_handler walt_single_thread_pipeline_handler;

extern unsigned int sysctl_sched_topapp_updownmigrate_0[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_topapp_updownmigrate_1[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_topapp_updownmigrate_2[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_foreground_updownmigrate_0[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_foreground_updownmigrate_1[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_foreground_updownmigrate_2[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_background_updownmigrate_0[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_background_updownmigrate_1[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_background_updownmigrate_2[NUM_UPDOWN_SETTINGS];
extern unsigned int
	sysctl_sched_other_cgroup_updownmigrate_0[NUM_UPDOWN_SETTINGS];
extern unsigned int
	sysctl_sched_other_cgroup_updownmigrate_1[NUM_UPDOWN_SETTINGS];
extern unsigned int
	sysctl_sched_other_cgroup_updownmigrate_2[NUM_UPDOWN_SETTINGS];
extern unsigned int sysctl_sched_wake_up_idle[2];
extern unsigned int sysctl_sched_sbt_pause_cpus;
extern unsigned int sysctl_sched_pipeline_cpus;
extern DECLARE_BITMAP(sysctl_bitmap, WALT_NR_CPUS);

extern unsigned int pipeline_lower_cluster_id, pipeline_higher_cluster_id;
extern bool single_cluster_pipeline;

void walt_sysctl_not_leak(struct ctl_table_header *header);
void walt_sysctl_trace_task(struct task_struct *task, int param, int value);
unsigned long walt_sysctl_lock_threshold_rq(void);
void walt_sysctl_unlock_threshold_rq(unsigned long flags);
struct rq *walt_sysctl_task_rq_lock(struct task_struct *task,
				    struct rq_flags *flags);
void walt_sysctl_task_rq_unlock(struct rq *rq, struct task_struct *task,
				struct rq_flags *flags);
bool walt_sysctl_task_dead(struct task_struct *task);
bool walt_sysctl_mask_intersects(const struct cpumask *first,
				 const struct cpumask *second);
void walt_sysctl_copy_mask(struct cpumask *dest, const struct cpumask *source);
void walt_sysctl_queue_migration(struct irq_work *work);
void rust_do_trace_sched_update_updown_migrate_values(unsigned int cluster,
						      unsigned int cgroup);

#ifndef __BINDGEN__
#include "../trace.h"

#define walt_sysctl_c_trace_task(task, param, value)                       \
	trace_sched_task_handler(task, param, value, CALLER_ADDR1,         \
				 CALLER_ADDR2, CALLER_ADDR3, CALLER_ADDR4, \
				 CALLER_ADDR5, CALLER_ADDR6)
#define walt_sysctl_c_lock_threshold_rq() \
	_raw_spin_lock_irqsave(           \
		&cpu_rq(cpumask_first(cpu_possible_mask))->__lock)
#define walt_sysctl_c_unlock_threshold_rq(flags) \
	raw_spin_unlock_irqrestore(              \
		&cpu_rq(cpumask_first(cpu_possible_mask))->__lock, flags)
#define walt_sysctl_c_task_dead(task) (READ_ONCE((task)->__state) == TASK_DEAD)
#endif

#endif

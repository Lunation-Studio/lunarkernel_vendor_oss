/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_COMMON_H
#define LUNAR_RUST_LUNAR_CSRC_COMMON_H

#include <linux/version.h>
#include <linux/cpufreq.h>
#include <linux/cpumask.h>
#include <linux/memcontrol.h>
#include <linux/module.h>
#include <linux/proc_fs.h>
#include <linux/seq_file.h>
#include <linux/sysfs.h>
#include <linux/vmstat.h>

#include "../include/rust_cgroup.h"

/* Process context; parent is NULL or a directory owned by the caller. */
struct proc_dir_entry *
lunar_rust_helper_shim_proc_mkdir(const char *name,
				  struct proc_dir_entry *parent);
/* Process context; parent, ops and data must outlive proc_remove(). */
struct proc_dir_entry *
lunar_rust_helper_shim_proc_create(const char *name, umode_t mode,
				   struct proc_dir_entry *parent,
				   const struct proc_ops *ops, void *data);
/* Process context, no callback lock held; caller owns this entry and its children. */
void lunar_rust_helper_shim_proc_remove(struct proc_dir_entry *entry);
/* Live proc inode in an active proc callback; removal protects the returned data. */
void *lunar_rust_helper_shim_proc_inode_data(const struct inode *inode);
/* Live proc file in an active proc callback; removal protects the returned data. */
void *lunar_rust_helper_shim_proc_file_data(const struct file *file);

/* Process context. Returns a counted kobject, or ERR_PTR; module may be NULL for builtins. */
struct kobject *lunar_rust_helper_shim_sysfs_parent(unsigned int parent,
						    struct module *module,
						    const char *module_name);

/* Process context; starts threadfn(data), returns a counted task or ERR_PTR. Data outlives stop. */
struct task_struct *
lunar_rust_helper_shim_kthread_run_get(int (*threadfn)(void *), void *data,
				       const char *name);
/* Only the calling task changes its state; callers provide the matching wake/schedule protocol. */
void lunar_rust_helper_shim_set_current_state(unsigned int state);
/* Any context; returned CPU may become stale immediately after migration. */
unsigned int lunar_rust_helper_shim_raw_cpu(void);
/* Process context, may sleep; freezes the calling task if a freeze is pending for it. */
bool lunar_rust_helper_shim_try_to_freeze(void);

/* Current process context only; no caller-held lock or task reference required. */
unsigned int lunar_rust_helper_shim_current_flags(void);
/* Current process context only; no caller-held lock required. */
int lunar_rust_helper_shim_current_prio(void);
/* Current process context; takes task_lock internally for the comm snapshot. */
bool lunar_rust_helper_shim_current_comm_eq(const char *name, bool leader);
/* Current process context; the current task keeps its leader and signal alive. */
short lunar_rust_helper_shim_current_leader_oom_score_adj(void);
/* Caller holds a task reference; helper takes RCU internally. Does not sleep. */
bool lunar_rust_helper_shim_frozen_state(struct task_struct *task);
bool lunar_rust_helper_task_freezer_state(struct task_struct *task);
bool lunar_rust_helper_task_get_live(struct task_struct *task);
unsigned int lunar_rust_helper_context_preempt_count(void);
bool lunar_rust_helper_context_irqs_disabled(void);
/* Only a lunar kthread's own context; caller manages the reclaim scope. */
void lunar_rust_helper_shim_set_reclaim_flags(bool on);

/* Any context; item must be a valid node_stat_item. No caller-held lock. */
unsigned long lunar_rust_helper_shim_node_stat(enum node_stat_item item);
/* Any context; item must be a valid node_stat_item. No caller-held lock. */
long lunar_rust_helper_shim_node_stat_raw(enum node_stat_item item);
/* Any context; item must be a valid zone_stat_item. No caller-held lock. */
unsigned long lunar_rust_helper_shim_zone_stat(enum zone_stat_item item);
/* Any context; approximate global counter, no caller-held lock. */
long lunar_rust_helper_shim_nr_swap_pages(void);
/* Any context; returns zero for an absent node. No caller-held lock. */
u64 lunar_rust_helper_shim_high_wmark_sum(int nid);
/* Caller holds a folio reference or a lock that prevents freeing/splitting it. */
unsigned long lunar_rust_helper_shim_folio_nr_pages(struct folio *folio);
/* Caller holds a folio reference or a lock that prevents freeing/splitting it. */
int lunar_rust_helper_shim_folio_mapcount(struct folio *folio);

/* Caller already holds a live memcg/css reference; adds one reference. */
void lunar_rust_helper_shim_memcg_get(struct mem_cgroup *memcg);
/* Caller owns the reference being released; does not access memcg afterwards. */
void lunar_rust_helper_shim_memcg_put(struct mem_cgroup *memcg);
/*
 * Current process context; takes RCU and kernfs rename protection internally.
 * Answers from the lunar_rust_helper_shim_cpuset_name_match() cache first.
 */
bool lunar_rust_helper_shim_current_css_name_eq(unsigned int subsys,
						const char *name);

/* Any context; cpu is below nr_cpu_ids. No caller-held lock. */
unsigned long lunar_rust_helper_shim_cpu_capacity(unsigned int cpu);
/* Any context; immutable boot-time CPU bound, no caller-held lock. */
unsigned int lunar_rust_helper_shim_nr_cpu_ids(void);
/* Any context; returns the next possible CPU, or nr_cpu_ids. No caller-held lock. */
unsigned int lunar_rust_helper_shim_next_possible_cpu(unsigned int start);
/* Process context; dst is exclusively owned. Takes cpus_read_lock internally. */
void lunar_rust_helper_shim_online_mask(struct cpumask *dst);
/* Current process context; mask is readable for this call. May sleep. */
int lunar_rust_helper_shim_set_current_affinity(const struct cpumask *mask);

/* Process context, no hotplug lock held; cpus is NULL or readable for this call. Sleeps. */
int lunar_rust_helper_shim_stop_machine(int (*fn)(void *), void *data,
					const struct cpumask *cpus);
/* Process context; cpu is possible. Sleeps until fn returned on cpu. */
int lunar_rust_helper_shim_stop_one_cpu(unsigned int cpu, int (*fn)(void *),
					void *arg);
/*
 * No rq or pi lock held; cpu is possible; work (a struct cpu_stop_work, see
 * src/kernel/cpu/stop.rs) is unused and stays untouched until fn starts.
 */
bool lunar_rust_helper_shim_stop_one_cpu_nowait(unsigned int cpu,
						int (*fn)(void *), void *arg,
						void *work);
/*
 * Process context, no hotplug lock held; cpu is possible. Sleeps until the stopper of cpu has
 * returned from every work queued before the call.
 */
int lunar_rust_helper_shim_stop_flush(unsigned int cpu);

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
/* Exclusively owned mask; cpu is below nr_cpu_ids. Non-atomic. */
void lunar_rust_helper_shim_cpumask_set(unsigned int cpu, struct cpumask *mask);
/* Exclusively owned mask; cpu is below nr_cpu_ids. Non-atomic. */
void lunar_rust_helper_shim_cpumask_clear(int cpu, struct cpumask *mask);
/* Readable mask; cpu is below nr_cpu_ids. */
bool lunar_rust_helper_shim_cpumask_test(int cpu, const struct cpumask *mask);
/* Exclusively owned mask; no caller-held lock. */
void lunar_rust_helper_shim_cpumask_setall(struct cpumask *mask);
/* Readable mask; no caller-held lock. */
bool lunar_rust_helper_shim_cpumask_empty(const struct cpumask *mask);
/* Readable mask; no caller-held lock. */
bool lunar_rust_helper_shim_cpumask_full(const struct cpumask *mask);
/* Readable mask; no caller-held lock. */
unsigned int lunar_rust_helper_shim_cpumask_weight(const struct cpumask *mask);
/* Readable src; dst: one writer, racy readers as in C; disjoint or same. */
void lunar_rust_helper_shim_cpumask_copy(struct cpumask *dst,
					 const struct cpumask *src);
/* Caller owns an off-stack allocation compatible with free_cpumask_var(). */
void lunar_rust_helper_shim_cpumask_free(struct cpumask *mask);
#endif

/* Process context; obtains a policy reference, or NULL. No caller-held lock. */
struct cpufreq_policy *lunar_rust_helper_shim_cpufreq_get(unsigned int cpu);
/* Process context; releases the caller's policy reference. */
void lunar_rust_helper_shim_cpufreq_put(struct cpufreq_policy *policy);
/* Process context; caller holds a policy reference; takes policy->rwsem internally. */
unsigned int lunar_rust_helper_shim_cpufreq_max(struct cpufreq_policy *policy);
/* Process context; caller holds a policy reference; takes policy->rwsem internally. */
unsigned int lunar_rust_helper_shim_cpufreq_min(struct cpufreq_policy *policy);
/* Process context; caller holds a policy reference and exclusively owns dst. */
void lunar_rust_helper_shim_cpufreq_cpus(struct cpufreq_policy *policy,
					 struct cpumask *dst);
/* Process context; caller holds a policy reference, index and freq are writable. */
bool lunar_rust_helper_shim_cpufreq_next(struct cpufreq_policy *policy,
					 size_t *index, unsigned int *freq);
/* Any context, no caller-held lock; get_jiffies_64 handles 32-bit sampling. */
u64 lunar_rust_helper_shim_jiffies64(void);

/* READ_ONCE/WRITE_ONCE storage access. Caller keeps the C scalar storage alive. */
#define LUNAR_SHIM_SCALAR_DECL(type, suffix)                        \
	type lunar_rust_helper_shim_read_##suffix(const type *ptr); \
	void lunar_rust_helper_shim_write_##suffix(type *ptr, type value)
LUNAR_SHIM_SCALAR_DECL(bool, bool);
LUNAR_SHIM_SCALAR_DECL(int, int);
LUNAR_SHIM_SCALAR_DECL(unsigned int, uint);
LUNAR_SHIM_SCALAR_DECL(long, long);
LUNAR_SHIM_SCALAR_DECL(unsigned long, ulong);
#undef LUNAR_SHIM_SCALAR_DECL
/* Parameter's charp pointer storage is live; caller holds kernel_param_lock for string use. */
const char *lunar_rust_helper_shim_read_charp(char *const *ptr);

#endif /* LUNAR_RUST_LUNAR_CSRC_COMMON_H */

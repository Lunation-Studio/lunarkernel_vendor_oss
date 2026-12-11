// SPDX-License-Identifier: GPL-2.0
#include <linux/version.h>
#include <linux/arch_topology.h>
#include <linux/cgroup.h>
#include <linux/cpu.h>
#include <linux/export.h>
#include <linux/freezer.h>
#include <linux/hash.h>
#include <linux/jiffies.h>
#include <linux/kernfs.h>
#include <linux/kthread.h>
#include <linux/mm.h>
#include <linux/node.h>
#include <linux/rcupdate.h>
#include <linux/sched/signal.h>
#include <linux/seqlock.h>
#include <linux/stop_machine.h>
#include <linux/suspend.h>
#include <linux/swap.h>

#include "common.h"

struct proc_dir_entry *
lunar_rust_helper_shim_proc_mkdir(const char *name,
				  struct proc_dir_entry *parent)
{
	return proc_mkdir(name, parent);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_proc_mkdir);

struct proc_dir_entry *
lunar_rust_helper_shim_proc_create(const char *name, umode_t mode,
				   struct proc_dir_entry *parent,
				   const struct proc_ops *ops, void *data)
{
	return proc_create_data(name, mode, parent, ops, data);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_proc_create);

void lunar_rust_helper_shim_proc_remove(struct proc_dir_entry *entry)
{
	proc_remove(entry);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_proc_remove);

void *lunar_rust_helper_shim_proc_inode_data(const struct inode *inode)
{
	return pde_data(inode);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_proc_inode_data);

void *lunar_rust_helper_shim_proc_file_data(const struct file *file)
{
	return pde_data(file_inode(file));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_proc_file_data);

struct kobject *lunar_rust_helper_shim_sysfs_parent(unsigned int parent,
						    struct module *module,
						    const char *module_name)
{
	struct kobject *kobj;

	switch (parent) {
	case 0:
		return NULL;
	case 1:
		kobj = kernel_kobj;
		break;
	case 2:
		kobj = mm_kobj;
		break;
	case 3:
#ifdef CONFIG_PM
		kobj = power_kobj;
#else
		kobj = NULL;
#endif
		break;
	case 4:
		if (module)
			return kobject_get(&module->mkobj.kobj);
		/* A builtin may have no /sys/module entry. Never fabricate one. */
		return kset_find_obj(module_kset, module_name) ?:
								 ERR_PTR(-ENOENT);
	default:
		return ERR_PTR(-EINVAL);
	}
	return kobj ? kobject_get(kobj) : ERR_PTR(-ENOENT);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_sysfs_parent);

unsigned int lunar_rust_helper_shim_current_flags(void)
{
	return READ_ONCE(current->flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_current_flags);

int lunar_rust_helper_shim_current_prio(void)
{
	return READ_ONCE(current->prio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_current_prio);

bool lunar_rust_helper_shim_current_comm_eq(const char *name, bool leader)
{
	char comm[TASK_COMM_LEN];
	struct task_struct *task = leader ? current->group_leader : current;

	get_task_comm(comm, task);
	return !strcmp(comm, name);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_current_comm_eq);

short lunar_rust_helper_shim_current_leader_oom_score_adj(void)
{
	return READ_ONCE(current->group_leader->signal->oom_score_adj);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_current_leader_oom_score_adj);

bool lunar_rust_helper_shim_frozen_state(struct task_struct *task)
{
	bool group = false;

#ifdef CONFIG_CGROUPS
	if (!(READ_ONCE(task->flags) & PF_KTHREAD)) {
		rcu_read_lock();
		group = test_bit(CGRP_FREEZE, &task_dfl_cgroup(task)->flags);
		rcu_read_unlock();
	}
#endif
	return freezing(task) || (READ_ONCE(task->__state) & TASK_FROZEN) ||
	       group || cgroup_task_frozen(task);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_frozen_state);

bool lunar_rust_helper_task_freezer_state(struct task_struct *task)
{
	bool group = false;

	if (freezing(task))
		return true;
#ifdef CONFIG_CGROUPS
	if (!(READ_ONCE(task->flags) & PF_KTHREAD)) {
		rcu_read_lock();
		group = test_bit(CGRP_FREEZE, &task_dfl_cgroup(task)->flags);
		rcu_read_unlock();
	}
#endif
	return group || cgroup_task_frozen(task);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_freezer_state);

bool lunar_rust_helper_task_get_live(struct task_struct *task)
{
	return refcount_inc_not_zero(&task->usage);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_get_live);

unsigned int lunar_rust_helper_context_preempt_count(void)
{
	return preempt_count();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_context_preempt_count);

bool lunar_rust_helper_context_irqs_disabled(void)
{
	return irqs_disabled();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_context_irqs_disabled);

void lunar_rust_helper_shim_set_reclaim_flags(bool on)
{
	if (on)
		current->flags |= PF_MEMALLOC | PF_KSWAPD;
	else
		current->flags &= ~(PF_MEMALLOC | PF_KSWAPD);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_set_reclaim_flags);

unsigned long lunar_rust_helper_shim_node_stat(enum node_stat_item item)
{
	return global_node_page_state(item);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_node_stat);

long lunar_rust_helper_shim_node_stat_raw(enum node_stat_item item)
{
	return atomic_long_read(&vm_node_stat[item]);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_node_stat_raw);

unsigned long lunar_rust_helper_shim_zone_stat(enum zone_stat_item item)
{
	return global_zone_page_state(item);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_zone_stat);

long lunar_rust_helper_shim_nr_swap_pages(void)
{
	return atomic_long_read(&nr_swap_pages);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_nr_swap_pages);

u64 lunar_rust_helper_shim_high_wmark_sum(int nid)
{
	u64 sum = 0;
	int i;

	if (nid < 0 || nid >= MAX_NUMNODES || !node_online(nid))
		return 0;
	for (i = 0; i < MAX_NR_ZONES; i++)
		sum += high_wmark_pages(&NODE_DATA(nid)->node_zones[i]);
	return sum;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_high_wmark_sum);

unsigned long lunar_rust_helper_shim_folio_nr_pages(struct folio *folio)
{
	return folio_nr_pages(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_folio_nr_pages);

int lunar_rust_helper_shim_folio_mapcount(struct folio *folio)
{
	return folio_mapcount(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_folio_mapcount);

void lunar_rust_helper_shim_memcg_get(struct mem_cgroup *memcg)
{
	css_get(&memcg->css);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_memcg_get);

void lunar_rust_helper_shim_memcg_put(struct mem_cgroup *memcg)
{
	css_put(&memcg->css);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_memcg_put);

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 15, 0) && \
	defined(CONFIG_CGROUPS) && defined(CONFIG_CPUSETS)
/*
 * Lockless cache of the names of top-level cpuset cgroups.
 *
 * kernfs frees a renamed node's old name without waiting for RCU, so kn->name
 * may only be read under kernfs_rename_lock, a global lock that hot paths
 * should not take on every call. A cgroup directory never moves to another
 * parent, and kernfs_rename_ns() bumps the parent's dir.rev once before it
 * swaps kn->name (kernfs_unlink_sibling) and once after
 * (kernfs_link_sibling); adding or removing a child bumps it too. kn->id
 * never changes and is unique within one hierarchy, but a new hierarchy
 * numbers its nodes and its root's dir.rev from the start again, so a slot is
 * also keyed by the hierarchy ID, which cgroup allocates cyclically. A slot
 * therefore stays valid for as long as the parent's dir.rev equals the
 * revision read before its name was copied: a rename that races with the copy
 * ends with a bump that makes the next lookup miss and copy the name again.
 *
 * Only direct children of the hierarchy root are cached, so the parent is the
 * root, which is never renamed or freed while the hierarchy is in use. The
 * root itself has an empty basename and is answered without the cache. From
 * 6.15 kernfs publishes parent and name with RCU, and this cache is not built.
 */
#define CPUSET_NAME_BITS 6
#define CPUSET_NAME_LEN 24

struct cpuset_name_slot {
	u64 id;
	unsigned long rev;
	int hierarchy;
	/* Bytes in name; zero for an unused slot. */
	u8 len;
	/* name holds only the first CPUSET_NAME_LEN - 1 bytes. */
	bool truncated;
	char name[CPUSET_NAME_LEN];
};

static struct cpuset_name_slot cpuset_names[1 << CPUSET_NAME_BITS];
static DEFINE_SEQLOCK(cpuset_names_lock);

static int cpuset_name_cmp(const char *cached, size_t len, bool truncated,
			   const char *name, size_t name_len, bool prefix)
{
	if (prefix)
		return name_len <= len && !memcmp(cached, name, name_len);
	return !truncated && name_len == len && !memcmp(cached, name, len);
}

int lunar_rust_helper_shim_cpuset_name_match(const char *name, bool prefix)
{
	struct cpuset_name_slot *slot;
	struct kernfs_node *kn, *parent;
	char copy[CPUSET_NAME_LEN];
	unsigned long rev, flags;
	size_t name_len, len;
	struct cgroup *cgrp;
	int hierarchy, ret;
	bool truncated;
	unsigned int seq;
	u64 id;

	name_len = strnlen(name, CPUSET_NAME_LEN);
	if (!name_len || name_len >= CPUSET_NAME_LEN)
		return -EAGAIN;

	rcu_read_lock();
	cgrp = task_css(current, cpuset_cgrp_id)->cgroup;
	kn = cgrp->kn;
	parent = READ_ONCE(kn->parent);
	if (!parent) {
		rcu_read_unlock();
		return 0;
	}
	if (parent->parent) {
		rcu_read_unlock();
		return -EAGAIN;
	}

	/* Read the revision before the name; kernfs bumps it with a plain store. */
	rev = data_race(smp_load_acquire(&parent->dir.rev));
	id = kn->id;
	hierarchy = cgrp->root->hierarchy_id;
	slot = &cpuset_names[hash_64(id, CPUSET_NAME_BITS)];
	do {
		seq = read_seqbegin(&cpuset_names_lock);
		ret = -ENOENT;
		len = min_t(size_t, slot->len, CPUSET_NAME_LEN - 1);
		if (len && slot->id == id && slot->rev == rev &&
		    slot->hierarchy == hierarchy)
			ret = cpuset_name_cmp(slot->name, len, slot->truncated,
					      name, name_len, prefix);
	} while (read_seqretry(&cpuset_names_lock, seq));
	if (ret >= 0) {
		rcu_read_unlock();
		return ret;
	}

	ret = kernfs_name(kn, copy, sizeof(copy));
	rcu_read_unlock();
	truncated = ret == -E2BIG;
	if (truncated)
		ret = CPUSET_NAME_LEN - 1;
	if (ret <= 0)
		return -EAGAIN;
	len = ret;

	write_seqlock_irqsave(&cpuset_names_lock, flags);
	slot->id = id;
	slot->rev = rev;
	slot->hierarchy = hierarchy;
	slot->len = len;
	slot->truncated = truncated;
	memcpy(slot->name, copy, len);
	write_sequnlock_irqrestore(&cpuset_names_lock, flags);

	return cpuset_name_cmp(copy, len, truncated, name, name_len, prefix);
}
#else
int lunar_rust_helper_shim_cpuset_name_match(const char *name, bool prefix)
{
	return -EAGAIN;
}
#endif
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpuset_name_match);

bool lunar_rust_helper_shim_current_css_name_eq(unsigned int subsys,
						const char *name)
{
#if defined(CONFIG_CGROUPS) && defined(CONFIG_CPUSETS)
	struct cgroup_subsys_state *css;
	char path[128];
	const char *last;
	int len, match;

	if (subsys != cpuset_cgrp_id)
		return false;

	/* The cache answers only paths far shorter than this buffer. */
	match = lunar_rust_helper_shim_cpuset_name_match(name, false);
	if (match >= 0)
		return match;

	rcu_read_lock();
	css = task_css(current, cpuset_cgrp_id);
	len = kernfs_path_from_node(css->cgroup->kn, NULL, path, sizeof(path));
	rcu_read_unlock();
	if (len < 0 || len >= sizeof(path) - 1)
		return false;
	last = strrchr(path, '/');
	return !strcmp(last ? last + 1 : path, name);
#else
	return false;
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_current_css_name_eq);

unsigned long lunar_rust_helper_shim_cpu_capacity(unsigned int cpu)
{
	return arch_scale_cpu_capacity(cpu);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpu_capacity);

unsigned int lunar_rust_helper_shim_nr_cpu_ids(void)
{
	return nr_cpu_ids;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_nr_cpu_ids);

unsigned int lunar_rust_helper_shim_next_possible_cpu(unsigned int start)
{
	return start ? cpumask_next(start - 1, cpu_possible_mask) :
		       cpumask_first(cpu_possible_mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_next_possible_cpu);

void lunar_rust_helper_shim_online_mask(struct cpumask *dst)
{
	cpus_read_lock();
	cpumask_copy(dst, cpu_online_mask);
	cpus_read_unlock();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_online_mask);

int lunar_rust_helper_shim_set_current_affinity(const struct cpumask *mask)
{
	return set_cpus_allowed_ptr(current, mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_set_current_affinity);

/* The Rust StopWork (src/kernel/cpu/stop.rs) holds a cpu_stop_work as six words. */
static_assert(sizeof(struct cpu_stop_work) == 6 * sizeof(unsigned long));
static_assert(__alignof__(struct cpu_stop_work) == __alignof__(unsigned long));

int lunar_rust_helper_shim_stop_machine(int (*fn)(void *), void *data,
					const struct cpumask *cpus)
{
	return stop_machine(fn, data, cpus);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_stop_machine);

int lunar_rust_helper_shim_stop_one_cpu(unsigned int cpu, int (*fn)(void *),
					void *arg)
{
	return stop_one_cpu(cpu, fn, arg);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_stop_one_cpu);

bool lunar_rust_helper_shim_stop_one_cpu_nowait(unsigned int cpu,
						int (*fn)(void *), void *arg,
						void *work)
{
	return stop_one_cpu_nowait(cpu, fn, arg, work);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_stop_one_cpu_nowait);

static int stop_noop(void *arg)
{
	return 0;
}

int lunar_rust_helper_shim_stop_flush(unsigned int cpu)
{
	int ret;

	cpus_read_lock();
	/*
	 * An online CPU's stopper runs its works in order. An offline CPU's stopper ran every
	 * queued work before it parked, and stop_one_cpu() returns -ENOENT there.
	 */
	ret = stop_one_cpu(cpu, stop_noop, NULL);
	cpus_read_unlock();
	return ret == -ENOENT ? 0 : ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_stop_flush);

#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
void lunar_rust_helper_shim_cpumask_set(unsigned int cpu, struct cpumask *mask)
{
	__cpumask_set_cpu(cpu, mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_set);

void lunar_rust_helper_shim_cpumask_clear(int cpu, struct cpumask *mask)
{
	__cpumask_clear_cpu(cpu, mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_clear);

bool lunar_rust_helper_shim_cpumask_test(int cpu, const struct cpumask *mask)
{
	return cpumask_test_cpu(cpu, mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_test);

void lunar_rust_helper_shim_cpumask_setall(struct cpumask *mask)
{
	cpumask_setall(mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_setall);

bool lunar_rust_helper_shim_cpumask_empty(const struct cpumask *mask)
{
	return cpumask_empty(mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_empty);

bool lunar_rust_helper_shim_cpumask_full(const struct cpumask *mask)
{
	return cpumask_full(mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_full);

unsigned int lunar_rust_helper_shim_cpumask_weight(const struct cpumask *mask)
{
	return cpumask_weight(mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_weight);

void lunar_rust_helper_shim_cpumask_copy(struct cpumask *dst,
					 const struct cpumask *src)
{
	cpumask_copy(dst, src);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_copy);

void lunar_rust_helper_shim_cpumask_free(struct cpumask *mask)
{
#ifdef CONFIG_CPUMASK_OFFSTACK
	free_cpumask_var(mask);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpumask_free);
#endif

struct cpufreq_policy *lunar_rust_helper_shim_cpufreq_get(unsigned int cpu)
{
	return cpu < nr_cpu_ids ? cpufreq_cpu_get(cpu) : NULL;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_get);

void lunar_rust_helper_shim_cpufreq_put(struct cpufreq_policy *policy)
{
	cpufreq_cpu_put(policy);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_put);

unsigned int lunar_rust_helper_shim_cpufreq_max(struct cpufreq_policy *policy)
{
	unsigned int value;

	down_read(&policy->rwsem);
	value = policy->cpuinfo.max_freq;
	up_read(&policy->rwsem);
	return value;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_max);

unsigned int lunar_rust_helper_shim_cpufreq_min(struct cpufreq_policy *policy)
{
	unsigned int value;

	down_read(&policy->rwsem);
	value = policy->cpuinfo.min_freq;
	up_read(&policy->rwsem);
	return value;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_min);

void lunar_rust_helper_shim_cpufreq_cpus(struct cpufreq_policy *policy,
					 struct cpumask *dst)
{
	down_read(&policy->rwsem);
	cpumask_copy(dst, policy->related_cpus);
	up_read(&policy->rwsem);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_cpus);

bool lunar_rust_helper_shim_cpufreq_next(struct cpufreq_policy *policy,
					 size_t *index, unsigned int *freq)
{
	struct cpufreq_frequency_table *entry;
	size_t i = 0;
	bool found = false;

	down_read(&policy->rwsem);
	/* An inactive policy's table may be freed already (driver ->exit). */
	if (policy_is_inactive(policy) || !policy->freq_table)
		goto out;
	cpufreq_for_each_entry(entry, policy->freq_table) {
		if (i++ < *index || entry->frequency == CPUFREQ_ENTRY_INVALID)
			continue;
		*index = i;
		*freq = entry->frequency;
		found = true;
		break;
	}
out:
	up_read(&policy->rwsem);
	return found;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_cpufreq_next);

u64 lunar_rust_helper_shim_jiffies64(void)
{
	return get_jiffies_64();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_jiffies64);

#define SHIM_SCALAR(type, suffix)                                         \
	type lunar_rust_helper_shim_read_##suffix(const type *ptr)        \
	{                                                                 \
		return READ_ONCE(*ptr);                                   \
	}                                                                 \
	EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_read_##suffix);          \
	void lunar_rust_helper_shim_write_##suffix(type *ptr, type value) \
	{                                                                 \
		WRITE_ONCE(*ptr, value);                                  \
	}                                                                 \
	EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_write_##suffix)
SHIM_SCALAR(bool, bool);
SHIM_SCALAR(int, int);
SHIM_SCALAR(unsigned int, uint);
SHIM_SCALAR(long, long);
SHIM_SCALAR(unsigned long, ulong);
#undef SHIM_SCALAR

const char *lunar_rust_helper_shim_read_charp(char *const *ptr)
{
	return READ_ONCE(*ptr);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_read_charp);

struct task_struct *
lunar_rust_helper_shim_kthread_run_get(int (*threadfn)(void *), void *data,
				       const char *name)
{
	struct task_struct *task = kthread_create(threadfn, data, "%s", name);

	if (!IS_ERR(task)) {
		get_task_struct(task);
		wake_up_process(task);
	}
	return task;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_kthread_run_get);

void lunar_rust_helper_shim_set_current_state(unsigned int state)
{
	set_current_state(state);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_set_current_state);

unsigned int lunar_rust_helper_shim_raw_cpu(void)
{
	return raw_smp_processor_id();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_raw_cpu);

bool lunar_rust_helper_shim_try_to_freeze(void)
{
	return try_to_freeze();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_shim_try_to_freeze);

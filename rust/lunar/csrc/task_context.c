// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */
#include <linux/cgroup.h>
#include <linux/interrupt.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/version.h>
#include "task_context.h"
u32 lunar_rust_helper_task_cpu_css_id(struct task_struct *p)
{
	struct css_set *set;
	struct cgroup_subsys_state *css;
	u32 id = ~0U;

	rcu_read_lock();
	set = rcu_dereference(p->cgroups);
	css = set ? READ_ONCE(set->subsys[cpu_cgrp_id]) : NULL;
	if (css)
		id = READ_ONCE(css->id);
	rcu_read_unlock();
	return id;
}

void lunar_rust_helper_task_fix_timer_slack(struct task_struct *p)
{
	u64 def = READ_ONCE(p->default_timer_slack_ns);
	u64 actual = READ_ONCE(p->timer_slack_ns);

	if (!def) {
		def = 50000;
		WRITE_ONCE(p->default_timer_slack_ns, def);
	}
	if (!actual) {
		unsigned int policy = READ_ONCE(p->policy);

		WRITE_ONCE(p->timer_slack_ns,
			   policy == 1 || policy == 2 || policy == 6 ? 0 : def);
	}
}

u64 lunar_rust_helper_task_vendor_read(struct task_struct *p, unsigned int slot)
{
	return READ_ONCE(p->android_vendor_data1[slot]);
}

void lunar_rust_helper_task_vendor_write(struct task_struct *p,
					 unsigned int slot, u64 value)
{
	WRITE_ONCE(p->android_vendor_data1[slot], value);
}

bool lunar_rust_helper_in_task(void)
{
	return in_task();
}

/* Reference identity for the int (*)(void __user *) callback API. */
int lunar_rust_helper_perf_ioctl_type(void __user *arg)
{
	return 0;
}

#include <linux/kernfs.h>
int lunar_rust_helper_sched_group_snapshot(struct cgroup_subsys_state *css,
					   char *path, unsigned int len,
					   int *level, u32 *id)
{
	struct kernfs_node *kn;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	struct kernfs_node *parent;
#endif
	int ret;

	if (css->cgroup->level != 1)
		return -EINVAL;
	rcu_read_lock();
	kn = css->cgroup->kn;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	/* r75 hides the parent field; pin it with the public kernfs API. */
	parent = kernfs_get_parent(kn);
	ret = kernfs_path_from_node(kn, parent, path, len);
	kernfs_put(parent);
#else
	ret = kernfs_path_from_node(kn, kn->parent, path, len);
#endif
	*level = css->cgroup->level;
	*id = css->id;
	rcu_read_unlock();
	return ret;
}

#include <linux/export.h>
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_cpu_css_id);
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_fix_timer_slack);
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_vendor_read);
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_vendor_write);
EXPORT_SYMBOL_GPL(lunar_rust_helper_in_task);
EXPORT_SYMBOL_GPL(lunar_rust_helper_perf_ioctl_type);
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_group_snapshot);

unsigned long lunar_rust_helper_irq_preempt_save(void)
{
	unsigned long flags;

	local_irq_save(flags);
	preempt_disable();
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_irq_preempt_save);

void lunar_rust_helper_irq_preempt_restore(unsigned long flags)
{
	local_irq_restore(flags);
	preempt_enable();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_irq_preempt_restore);

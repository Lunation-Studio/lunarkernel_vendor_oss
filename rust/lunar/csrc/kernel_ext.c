// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/cgroup.h>
#include <linux/cpumask.h>
#include <linux/export.h>
#include <linux/irqflags.h>
#include <linux/kernfs.h>
#include <linux/mm.h>
#include <linux/notifier.h>
#include <linux/of.h>
#include <linux/preempt.h>
#include <linux/rculist.h>
#include <linux/sched.h>
#include <linux/sched/signal.h>
#include <linux/sched/task.h>

#include "kernel_ext.h"

unsigned long lunar_rust_helper_irq_save(void)
{
	unsigned long flags;

	local_irq_save(flags);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_irq_save);

void lunar_rust_helper_irq_restore(unsigned long flags)
{
	local_irq_restore(flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_irq_restore);

bool lunar_rust_helper_in_interrupt(void)
{
	return in_interrupt();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_in_interrupt);

bool lunar_rust_helper_cpus_all_present(void)
{
	return cpumask_equal(cpu_present_mask, cpu_online_mask);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_cpus_all_present);

struct task_struct *lunar_rust_helper_process_next(struct task_struct *p)
{
	struct task_struct *next = next_task(p ? p : &init_task);

	return next == &init_task ? NULL : next;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_process_next);

struct task_struct *lunar_rust_helper_thread_next(struct task_struct *p,
						  struct task_struct *t)
{
	struct list_head *head = &p->signal->thread_head;
	struct list_head *pos = t ? &t->thread_node : head;
	struct task_struct *next;

	next = list_entry_rcu(pos->next, struct task_struct, thread_node);
	return &next->thread_node == head ? NULL : next;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_thread_next);

int lunar_rust_helper_task_running_cpu(struct task_struct *p)
{
	unsigned int cpu = task_cpu(p);

	if (READ_ONCE(p->on_cpu) && cpu < nr_cpu_ids && cpu_online(cpu))
		return cpu;
	return -1;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_running_cpu);

u64 lunar_rust_helper_task_oem_read(struct task_struct *p, unsigned int slot)
{
	return READ_ONCE(p->android_oem_data1[slot]);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_oem_read);

void lunar_rust_helper_task_oem_write(struct task_struct *p, unsigned int slot,
				      u64 value)
{
	WRITE_ONCE(p->android_oem_data1[slot], value);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_oem_write);

unsigned long lunar_rust_helper_totalram_pages(void)
{
	return totalram_pages();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_totalram_pages);

int lunar_rust_helper_css_kernfs_path(struct cgroup_subsys_state *css,
				      char *buf, size_t len)
{
	return kernfs_path_from_node(css->cgroup->kn, NULL, buf, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_css_kernfs_path);

int lunar_rust_helper_css_name(struct cgroup_subsys_state *css, char *buf,
			       size_t len)
{
	return cgroup_name(css->cgroup, buf, len);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_css_name);

struct device_node *lunar_rust_helper_node_get(struct device_node *node)
{
	return of_node_get(node);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_get);

int lunar_rust_helper_kcfi_ref_notifier(struct notifier_block *nb,
					unsigned long action, void *data)
{
	return NOTIFY_DONE;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_kcfi_ref_notifier);

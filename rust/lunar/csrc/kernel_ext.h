/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Kernel helpers of the lunar crate for the procfs, notifier, task, CPU and
 * cgroup interfaces added after the first helper units. A separate translation
 * unit, so that the DWARF and CRCs of the existing helper exports stay as
 * they are. Every function is exported GPL-only as lunar_rust_helper_<name>;
 * bindgen strips the prefix.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_KERNEL_EXT_H
#define LUNAR_RUST_LUNAR_CSRC_KERNEL_EXT_H

#include <linux/types.h>

struct cgroup_subsys_state;
struct device_node;
struct notifier_block;
struct task_struct;

/* linux/irqflags.h: the saved flags belong to the calling task and CPU. */
unsigned long lunar_rust_helper_irq_save(void);
void lunar_rust_helper_irq_restore(unsigned long flags);

/* linux/preempt.h */
bool lunar_rust_helper_in_interrupt(void);

/* linux/cpumask.h: the caller holds the CPU hotplug read lock. */
bool lunar_rust_helper_cpus_all_present(void);

/*
 * linux/sched/signal.h: one step of for_each_process and for_each_thread. The
 * caller holds the RCU read lock. NULL starts the walk and is returned at its
 * end.
 */
struct task_struct *lunar_rust_helper_process_next(struct task_struct *p);
struct task_struct *lunar_rust_helper_thread_next(struct task_struct *p,
						  struct task_struct *t);

/* The CPU of a task that runs now and is online there, or -1. Racy, as in C. */
int lunar_rust_helper_task_running_cpu(struct task_struct *p);

/* READ_ONCE and WRITE_ONCE of task->android_oem_data1[slot]. */
u64 lunar_rust_helper_task_oem_read(struct task_struct *p, unsigned int slot);
void lunar_rust_helper_task_oem_write(struct task_struct *p, unsigned int slot,
				      u64 value);

/* linux/mm.h */
unsigned long lunar_rust_helper_totalram_pages(void);

/* kernfs_path_from_node() of the css's cgroup, from the root. */
int lunar_rust_helper_css_kernfs_path(struct cgroup_subsys_state *css,
				      char *buf, size_t len);

/*
 * linux/cgroup.h: cgroup_name() of the css's cgroup, copied under kernfs's
 * rename lock: "/" for the root, truncated to len - 1 bytes and terminated
 * when len is not 0.
 */
int lunar_rust_helper_css_name(struct cgroup_subsys_state *css, char *buf,
			       size_t len);

/* linux/of.h: of_node_get(), a static inline without CONFIG_OF_DYNAMIC. */
struct device_node *lunar_rust_helper_node_get(struct device_node *node);

/* Reference identity for the notifier_fn_t callback type; never called. */
int lunar_rust_helper_kcfi_ref_notifier(struct notifier_block *nb,
					unsigned long action, void *data);

#endif /* LUNAR_RUST_LUNAR_CSRC_KERNEL_EXT_H */

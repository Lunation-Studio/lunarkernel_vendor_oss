/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_TASK_CONTEXT_H
#define LUNAR_RUST_LUNAR_CSRC_TASK_CONTEXT_H
#include <linux/sched.h>
u32 lunar_rust_helper_task_cpu_css_id(struct task_struct *p);
void lunar_rust_helper_task_fix_timer_slack(struct task_struct *p);
u64 lunar_rust_helper_task_vendor_read(struct task_struct *p,
				       unsigned int slot);
void lunar_rust_helper_task_vendor_write(struct task_struct *p,
					 unsigned int slot, u64 value);
bool lunar_rust_helper_in_task(void);
int lunar_rust_helper_perf_ioctl_type(void __user *arg);
struct cgroup_subsys_state;
int lunar_rust_helper_sched_group_snapshot(struct cgroup_subsys_state *css,
					   char *path, unsigned int len,
					   int *level, u32 *id);
unsigned long lunar_rust_helper_irq_preempt_save(void);
void lunar_rust_helper_irq_preempt_restore(unsigned long flags);
#endif

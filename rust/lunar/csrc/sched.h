/* SPDX-License-Identifier: GPL-2.0 */
/* Callers establish task/rq liveness, CPU bounds and scheduler locking. */
#ifndef LUNAR_RUST_LUNAR_CSRC_SCHED_H
#define LUNAR_RUST_LUNAR_CSRC_SCHED_H

#include <linux/sched.h>
struct rq;
struct rq *lunar_rust_helper_sched_rq(int cpu);
u64 lunar_rust_helper_sched_rq_clock(struct rq *rq);
struct rq *lunar_rust_helper_sched_task_lock(struct task_struct *p,
					     unsigned long *storage);
void lunar_rust_helper_sched_task_unlock(struct task_struct *p,
					 unsigned long *storage);
bool lunar_rust_helper_sched_task_on_ext(struct task_struct *p);
bool lunar_rust_helper_sched_ext_enabled(void);
unsigned long lunar_rust_helper_sched_arch_capacity(int cpu);
void lunar_rust_helper_sched_rq_lock(struct rq *rq, unsigned long *storage);
void lunar_rust_helper_sched_rq_unlock(unsigned long *storage);
unsigned long lunar_rust_helper_sched_double_rq_lock(struct rq *rq1,
						     struct rq *rq2);
void lunar_rust_helper_sched_double_rq_unlock(struct rq *rq1, struct rq *rq2,
					      unsigned long flags);
u64 lunar_rust_helper_sched_rq_clock_task(struct rq *rq);
void lunar_rust_helper_sched_update_rq_clock(struct rq *rq);
int lunar_rust_helper_sched_task_class(struct task_struct *p);
bool lunar_rust_helper_sched_task_in_iowait(struct task_struct *p);
void lunar_rust_helper_lockdep_assert_irqs_enabled(void);

void lunar_rust_helper_sched_warn(bool condition);

#endif

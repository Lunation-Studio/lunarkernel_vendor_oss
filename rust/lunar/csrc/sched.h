/* SPDX-License-Identifier: GPL-2.0 */
/* Callers establish task/rq liveness, CPU bounds and scheduler locking. */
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

void lunar_rust_helper_sched_warn(bool condition);

// SPDX-License-Identifier: GPL-2.0
/* Generic scheduler macro/inline bridges; isolate existing helper DWARF. */
#include <linux/export.h>
#include "../../../../kernel/sched/sched.h"
#include "sched.h"
struct lunar_task_lock {
	struct rq *rq;
	struct rq_flags flags;
};

static_assert(sizeof(struct lunar_task_lock) <= 4 * sizeof(unsigned long));
static_assert(__alignof__(struct lunar_task_lock) <=
	      __alignof__(unsigned long));
struct rq *lunar_rust_helper_sched_rq(int cpu)
{
	return cpu_rq(cpu);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_rq);

u64 lunar_rust_helper_sched_rq_clock(struct rq *rq)
{
	return rq_clock(rq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_rq_clock);

struct rq *lunar_rust_helper_sched_task_lock(struct task_struct *p,
					     unsigned long *storage)
{
	struct lunar_task_lock *lock = (void *)storage;

	memset(lock, 0, sizeof(*lock));
	lock->rq = task_rq_lock(p, &lock->flags);
	return lock->rq;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_lock);

void lunar_rust_helper_sched_task_unlock(struct task_struct *p,
					 unsigned long *storage)
{
	struct lunar_task_lock *lock = (void *)storage;

	task_rq_unlock(lock->rq, p, &lock->flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_unlock);

bool lunar_rust_helper_sched_task_on_ext(struct task_struct *p)
{
	return task_on_scx(p);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_on_ext);

bool lunar_rust_helper_sched_ext_enabled(void)
{
	return scx_enabled();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_ext_enabled);

unsigned long lunar_rust_helper_sched_arch_capacity(int cpu)
{
	return arch_scale_cpu_capacity(cpu);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_arch_capacity);

void lunar_rust_helper_sched_warn(bool condition)
{
	WARN_ON(condition);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_warn);

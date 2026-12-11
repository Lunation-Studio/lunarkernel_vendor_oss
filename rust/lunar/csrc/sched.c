// SPDX-License-Identifier: GPL-2.0
/* Generic scheduler macro/inline bridges; isolate existing helper DWARF. */
#include <linux/export.h>
#include <../kernel/sched/sched.h>
#include "sched.h"
struct task_lock_storage {
	struct rq *rq;
	struct rq_flags flags;
};

static_assert(sizeof(struct task_lock_storage) <= 4 * sizeof(unsigned long));
static_assert(__alignof__(struct task_lock_storage) <=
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
	struct task_lock_storage *lock = (void *)storage;

	/* Taking a lock that this task already holds would deadlock. */
	lockdep_assert_not_held(&p->pi_lock);
	lockdep_assert_not_held(__rq_lockp(task_rq(p)));
	memset(lock, 0, sizeof(*lock));
	lock->rq = task_rq_lock(p, &lock->flags);
	return lock->rq;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_lock);

void lunar_rust_helper_sched_task_unlock(struct task_struct *p,
					 unsigned long *storage)
{
	struct task_lock_storage *lock = (void *)storage;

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

void lunar_rust_helper_sched_rq_lock(struct rq *rq, unsigned long *storage)
{
	struct task_lock_storage *lock = (void *)storage;

	lockdep_assert_not_held(__rq_lockp(rq));
	memset(lock, 0, sizeof(*lock));
	lock->rq = rq;
	rq_lock_irqsave(rq, &lock->flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_rq_lock);

void lunar_rust_helper_sched_rq_unlock(unsigned long *storage)
{
	struct task_lock_storage *lock = (void *)storage;

	rq_unlock_irqrestore(lock->rq, &lock->flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_rq_unlock);

unsigned long lunar_rust_helper_sched_double_rq_lock(struct rq *rq1,
						     struct rq *rq2)
{
	unsigned long flags;

	lockdep_assert_not_held(__rq_lockp(rq1));
	lockdep_assert_not_held(__rq_lockp(rq2));
	local_irq_save(flags);
	double_rq_lock(rq1, rq2);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_double_rq_lock);

void lunar_rust_helper_sched_double_rq_unlock(struct rq *rq1, struct rq *rq2,
					      unsigned long flags)
{
	double_rq_unlock(rq1, rq2);
	local_irq_restore(flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_double_rq_unlock);

u64 lunar_rust_helper_sched_rq_clock_task(struct rq *rq)
{
	return rq_clock_task(rq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_rq_clock_task);

void lunar_rust_helper_sched_update_rq_clock(struct rq *rq)
{
	update_rq_clock(rq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_update_rq_clock);

/* The order of enum Class in rust/lunar/src/kernel/task.rs. */
int lunar_rust_helper_sched_task_class(struct task_struct *p)
{
	const struct sched_class *class = READ_ONCE(p->sched_class);

	if (class == &stop_sched_class)
		return 0;
	if (class == &dl_sched_class)
		return 1;
	if (class == &rt_sched_class)
		return 2;
	if (class == &fair_sched_class)
		return 3;
#ifdef CONFIG_SCHED_CLASS_EXT
	if (class == &ext_sched_class)
		return 4;
#endif
	return 5;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_class);

bool lunar_rust_helper_sched_task_in_iowait(struct task_struct *p)
{
	return p->in_iowait;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_task_in_iowait);

void lunar_rust_helper_lockdep_assert_irqs_enabled(void)
{
	lockdep_assert_irqs_enabled();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_lockdep_assert_irqs_enabled);

void lunar_rust_helper_sched_warn(bool condition)
{
	WARN_ON(condition);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_sched_warn);

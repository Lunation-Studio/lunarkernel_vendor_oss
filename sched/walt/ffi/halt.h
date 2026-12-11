/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_HALT_H
#define LUNAR_SCHED_WALT_HALT_H

#include <linux/cpumask.h>
#include <linux/sched/prio.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_halt_abi {
	WALT_HALT_DRAIN_PRIORITY = MAX_RT_PRIO - 1,
	WALT_HALT_PARTIAL_CAP = PARTIAL_HALT_CAP,
};

void rust_do_trace_halt_cpus_start(struct cpumask *cpus, unsigned char halt);
void rust_do_trace_halt_cpus(struct cpumask *cpus, u64 start_time,
			     unsigned char halt, int err,
			     enum pause_client client);
bool cpus_halted_by_client_rust(struct cpumask *cpus, enum pause_client client);

#ifndef __BINDGEN__
#include <linux/sched/isolation.h>
#include <linux/sched/task.h>
#include <asm/barrier.h>

#include "../trace.h"

/* Exported by the scheduler core without a prototype in its headers. */
void __balance_callbacks(struct rq *rq);

LUNAR_RUST_HELPER bool walt_halt_trace_enabled(void)
{
	return trace_halt_cpus_enabled();
}

LUNAR_RUST_HELPER void walt_halt_wmb(void)
{
	/* Orders the halt mask update, as halt_cpus() and start_cpus() did. */
	wmb();
}

LUNAR_RUST_HELPER bool walt_halt_is_state1(void)
{
	return is_state1();
}

LUNAR_RUST_HELPER int walt_halt_cluster_id(int cpu)
{
	return cpu_cluster(cpu)->id;
}

LUNAR_RUST_HELPER const struct cpumask *walt_halt_cluster_cpus(int cpu)
{
	return &cpu_cluster(cpu)->cpus;
}

LUNAR_RUST_HELPER void walt_halt_debug_failure(int ret,
					       const struct cpumask *cpus)
{
	pr_debug("halt_cpus failure ret=%d cpus=%*pbl\n", ret,
		 cpumask_pr_args(cpus));
}

LUNAR_RUST_HELPER void walt_halt_thread_error(void)
{
	pr_err("Error creating walt drain thread\n");
}

/* The sleep of the drain thread between requests. */
LUNAR_RUST_HELPER void walt_halt_drain_sleep(void)
{
	set_current_state(TASK_INTERRUPTIBLE);
	schedule();
	set_current_state(TASK_RUNNING);
}

LUNAR_RUST_HELPER bool walt_halt_housekeeping(int cpu)
{
	return housekeeping_cpu(cpu, HK_TYPE_TIMER);
}

LUNAR_RUST_HELPER const struct cpumask *walt_halt_housekeeping_mask(void)
{
	return housekeeping_cpumask(HK_TYPE_TIMER);
}

LUNAR_RUST_HELPER const struct cpumask *walt_halt_dying_mask(void)
{
	return cpu_dying_mask;
}

LUNAR_RUST_HELPER unsigned int
walt_halt_any_and_distribute(const struct cpumask *src1p,
			     const struct cpumask *src2p)
{
	return cpumask_any_and_distribute(src1p, src2p);
}

LUNAR_RUST_HELPER unsigned int
walt_halt_cpumask_next(int n, const struct cpumask *srcp)
{
	return cpumask_next(n, srcp);
}

LUNAR_RUST_HELPER bool walt_halt_kthread(struct task_struct *p)
{
	return p->flags & PF_KTHREAD;
}

LUNAR_RUST_HELPER bool walt_halt_migration_disabled(struct task_struct *p)
{
	return is_migration_disabled(p);
}

LUNAR_RUST_HELPER bool walt_halt_compat_execve(struct task_struct *p)
{
	return is_compat_thread(task_thread_info(p)) && p->in_execve;
}

/* The runqueue and task state of the stopper's drain, in C's order of use. */
LUNAR_RUST_HELPER struct rq *walt_halt_this_rq(void)
{
	return this_rq();
}

LUNAR_RUST_HELPER int walt_halt_cpu_of(struct rq *rq)
{
	return cpu_of(rq);
}

LUNAR_RUST_HELPER struct task_struct *walt_halt_rq_stop(struct rq *rq)
{
	return rq->stop;
}

LUNAR_RUST_HELPER void walt_halt_set_rq_stop(struct rq *rq,
					     struct task_struct *stop)
{
	rq->stop = stop;
}

LUNAR_RUST_HELPER unsigned int walt_halt_nr_running(struct rq *rq)
{
	return rq->nr_running;
}

LUNAR_RUST_HELPER void walt_halt_rq_lock_irqsave(struct rq *rq,
						 struct rq_flags *rf)
{
	rq_lock_irqsave(rq, rf);
}

LUNAR_RUST_HELPER void walt_halt_rq_unlock(struct rq *rq, struct rq_flags *rf)
{
	rq_unlock(rq, rf);
}

LUNAR_RUST_HELPER void walt_halt_rq_unpin_lock(struct rq *rq,
					       struct rq_flags *rf)
{
	rq_unpin_lock(rq, rf);
}

LUNAR_RUST_HELPER void walt_halt_rq_repin_lock(struct rq *rq,
					       struct rq_flags *rf)
{
	rq_repin_lock(rq, rf);
}

LUNAR_RUST_HELPER void walt_halt_raw_rq_lock(struct rq *rq)
{
	raw_spin_rq_lock(rq);
}

LUNAR_RUST_HELPER void walt_halt_raw_rq_unlock_irqrestore(struct rq *rq,
							  unsigned long flags)
{
	raw_spin_rq_unlock_irqrestore(rq, flags);
}

/* Notes the clock update in the saved flags, as rq_unpin_lock() would. */
LUNAR_RUST_HELPER void walt_halt_note_clock_update(struct rq_flags *rf)
{
#ifdef CONFIG_SCHED_DEBUG
	rf->clock_update_flags |= RQCF_UPDATED;
#endif
}

LUNAR_RUST_HELPER void walt_halt_pi_lock(struct task_struct *p)
{
	raw_spin_lock(&p->pi_lock);
}

LUNAR_RUST_HELPER void walt_halt_pi_unlock(struct task_struct *p)
{
	raw_spin_unlock(&p->pi_lock);
}

LUNAR_RUST_HELPER bool walt_halt_per_cpu_kthread(struct task_struct *p)
{
	return is_per_cpu_kthread(p);
}

LUNAR_RUST_HELPER bool walt_halt_task_rq_is(struct task_struct *p,
					    struct rq *rq)
{
	return task_rq(p) == rq;
}

LUNAR_RUST_HELPER bool walt_halt_task_on_rq_queued(struct task_struct *p)
{
	return task_on_rq_queued(p);
}

LUNAR_RUST_HELPER void walt_halt_assert_rq(struct rq *rq, struct task_struct *p)
{
	walt_lockdep_assert_rq(rq, p);
}

LUNAR_RUST_HELPER void walt_halt_set_migrating(struct task_struct *p)
{
	p->on_rq = TASK_ON_RQ_MIGRATING;
}

LUNAR_RUST_HELPER void walt_halt_set_queued(struct task_struct *p)
{
	p->on_rq = TASK_ON_RQ_QUEUED;
}

LUNAR_RUST_HELPER void walt_halt_list_init(struct list_head *tasks)
{
	INIT_LIST_HEAD(tasks);
}

LUNAR_RUST_HELPER void walt_halt_list_add(struct task_struct *p,
					  struct list_head *tasks)
{
	list_add(&p->se.group_node, tasks);
}

LUNAR_RUST_HELPER bool walt_halt_list_empty(struct list_head *tasks)
{
	return list_empty(tasks);
}

/* Takes the first task off the list (list_first_entry(), list_del_init()). */
LUNAR_RUST_HELPER struct task_struct *
walt_halt_list_take(struct list_head *tasks)
{
	struct task_struct *p;

	p = list_first_entry(tasks, struct task_struct, se.group_node);
	list_del_init(&p->se.group_node);
	return p;
}

LUNAR_RUST_HELPER void walt_halt_check_rq(struct task_struct *p, struct rq *rq)
{
	/* checkpatch: allow AVOID_BUG: Keep the stopper's re-attach invariant. */
	BUG_ON(task_rq(p) != rq);
}

LUNAR_RUST_HELPER void walt_halt_clear_enqueue_counter(int cpu)
{
	per_cpu(walt_rq, cpu).enqueue_counter = 0;
}

LUNAR_RUST_HELPER u32 walt_halt_enqueue_counter(int cpu)
{
	return per_cpu(walt_rq, cpu).enqueue_counter;
}

LUNAR_RUST_HELPER void walt_halt_report_reenqueue(int cpu)
{
	/* checkpatch: allow AVOID_BUG: Keep the WALT re-enqueue diagnostic. */
	WALT_BUG(WALT_BUG_WALT, NULL, "cpu: %d task was re-enqueued", cpu);
}

LUNAR_RUST_HELPER void walt_halt_balance_callbacks(struct rq *rq)
{
	__balance_callbacks(rq);
}
#endif

#endif

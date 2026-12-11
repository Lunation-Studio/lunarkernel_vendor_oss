/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_LB_H
#define LUNAR_SCHED_WALT_LB_H

#include <linux/sched.h>
#include <linux/sched/task.h>
#include <lunar/layout.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

/* The runqueue fields that the load balancer reads in its loops. */
enum walt_lb_layout {
	LUNAR_FIELD(LB_RQ_ACTIVE_BALANCE, rq, active_balance),
	LUNAR_FIELD(LB_RQ_PUSH_CPU, rq, push_cpu),
	LUNAR_FIELD(LB_RQ_MISFIT_TASK_LOAD, rq, misfit_task_load),
	LUNAR_FIELD(LB_RQ_CLOCK, rq, clock),
	LUNAR_FIELD(LB_RQ_AVG_IDLE, rq, avg_idle),
	LUNAR_FIELD(LB_RQ_IDLE_STAMP, rq, idle_stamp),
	LUNAR_FIELD(LB_RQ_TTWU_PENDING, rq, ttwu_pending),
	LUNAR_FIELD(LB_RQ_NR_IOWAIT, rq, nr_iowait),
	LUNAR_FIELD(LB_RQ_RT_QUEUED, rq, rt.rt_queued),
	LUNAR_FIELD(LB_RQ_PUSHABLE, rq, rt.pushable_tasks.node_list),
};

enum walt_lb_abi {
	WALT_LB_TASK_SIZE = sizeof(struct task_struct),
	WALT_LB_NOHZ_KICK_MASK = NOHZ_KICK_MASK,
	WALT_LB_LOW_LATENCY_MASK = WALT_LOW_LATENCY_BIT_MASK,
	WALT_LB_STORAGE_UTIL = MIN_UTIL_FOR_STORAGE_BALANCING,
	WALT_LB_RESERVED_BIT = CPU_RESERVED,
};

void rust_do_trace_walt_lb_cpu_util(int cpu, struct walt_rq *wrq);
void rust_do_trace_walt_find_busiest_queue(int dst_cpu, int busiest_cpu,
					   unsigned long src_mask);
void rust_do_trace_walt_newidle_balance(int this_cpu, int busy_cpu, int pulled,
					bool help_min_cap, bool enough_idle,
					struct task_struct *p);
void rust_do_trace_walt_active_load_balance(struct task_struct *p, int prev_cpu,
					    int new_cpu,
					    struct walt_task_struct *wts);
void rust_do_trace_walt_nohz_balance_kick(struct rq *rq);
void rust_do_trace_walt_oscillate(struct task_struct *p, int src_cpu,
				  int dst_cpu, int oscillate_cpu,
				  unsigned int reason);

/* The callbacks that C calls, implemented in Rust. */
int stop_walt_lb_active_migration_rust(void *data);
void walt_lb_rotate_work_func(struct work_struct *work);
void walt_lb_rotate_work_func_rust(struct work_struct *work);
void walt_smp_newidle_balance(void *ignored);
void walt_smp_newidle_balance_rust(void *ignored);

#ifndef __BINDGEN__
#include <linux/stop_machine.h>
#include <linux/workqueue.h>

#include "../trace.h"

/* The plain runqueue lock, as the C balancer took it: no rq_pin_lock(). */
LUNAR_RUST_HELPER unsigned long walt_lb_lock_irqsave(struct rq *rq)
{
	unsigned long flags;

	raw_spin_lock_irqsave(&rq->__lock, flags);
	return flags;
}

LUNAR_RUST_HELPER void walt_lb_unlock_irqrestore(struct rq *rq,
						 unsigned long flags)
{
	raw_spin_unlock_irqrestore(&rq->__lock, flags);
}

LUNAR_RUST_HELPER void walt_lb_raw_lock(struct rq *rq)
{
	raw_spin_lock(&rq->__lock);
}

LUNAR_RUST_HELPER void walt_lb_raw_unlock(struct rq *rq)
{
	raw_spin_unlock(&rq->__lock);
}

LUNAR_RUST_HELPER void walt_lb_raw_lock_irq(struct rq *rq)
{
	raw_spin_lock_irq(&rq->__lock);
}

LUNAR_RUST_HELPER void walt_lb_local_irq_enable(void)
{
	local_irq_enable();
}

LUNAR_RUST_HELPER void walt_lb_double_unlock(struct rq *rq1, struct rq *rq2)
{
	double_rq_unlock(rq1, rq2);
}

LUNAR_RUST_HELPER unsigned long walt_lb_double_lock_irqsave(struct rq *rq1,
							    struct rq *rq2)
{
	unsigned long flags;

	local_irq_save(flags);
	double_rq_lock(rq1, rq2);
	return flags;
}

LUNAR_RUST_HELPER void walt_lb_double_unlock_irqrestore(struct rq *rq1,
							struct rq *rq2,
							unsigned long flags)
{
	double_rq_unlock(rq1, rq2);
	local_irq_restore(flags);
}

LUNAR_RUST_HELPER void walt_lb_double_lock_balance(struct rq *this_rq,
						   struct rq *busiest)
{
	double_lock_balance(this_rq, busiest);
}

LUNAR_RUST_HELPER void walt_lb_double_unlock_balance(struct rq *this_rq,
						     struct rq *busiest)
{
	double_unlock_balance(this_rq, busiest);
}

LUNAR_RUST_HELPER void walt_lb_unpin(struct rq *rq, struct rq_flags *rf)
{
	rq_unpin_lock(rq, rf);
}

LUNAR_RUST_HELPER void walt_lb_repin(struct rq *rq, struct rq_flags *rf)
{
	rq_repin_lock(rq, rf);
}

LUNAR_RUST_HELPER void walt_lb_rq_lock(struct rq *rq, struct rq_flags *rf)
{
	rq_lock(rq, rf);
}

LUNAR_RUST_HELPER void walt_lb_rq_unlock(struct rq *rq, struct rq_flags *rf)
{
	rq_unlock(rq, rf);
}

LUNAR_RUST_HELPER void walt_lb_get_task(struct task_struct *p)
{
	get_task_struct(p);
}

LUNAR_RUST_HELPER void walt_lb_put_task(struct task_struct *p)
{
	put_task_struct(p);
}

/* The check of walt_detach_task() before it dequeues the task. */
LUNAR_RUST_HELPER void walt_lb_check_delayed(struct task_struct *p,
					     struct rq *src_rq,
					     struct rq *dst_rq)
{
	if (p->se.sched_delayed)
		/* checkpatch: allow AVOID_BUG: Keep the WALT delayed-dequeue diagnostic. */
		WALT_BUG(
			WALT_BUG_WALT, p,
			"Dequeuing when task is delayed: src_cpu=%d dst_cpu=%d\n",
			cpu_of(src_rq), cpu_of(dst_rq));
}

LUNAR_RUST_HELPER bool walt_lb_task_fits_max(struct task_struct *p, int cpu)
{
	return task_fits_max(p, cpu);
}

LUNAR_RUST_HELPER int walt_lb_per_task_boost(struct task_struct *p)
{
	return per_task_boost(p);
}

LUNAR_RUST_HELPER bool walt_lb_rtg_status(struct task_struct *p)
{
	return walt_get_rtg_status(p);
}

LUNAR_RUST_HELPER bool walt_lb_reject_partialhalt(struct task_struct *p,
						  int cpu)
{
	return task_reject_partialhalt_cpu(p, cpu);
}

/* The OEM hooks exist only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls these only then. */
LUNAR_RUST_HELPER bool walt_lb_oem_priority_task(struct task_struct *p)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_priority_task(p);
	return false;
}

LUNAR_RUST_HELPER bool walt_lb_oem_skip_migration_cpu(struct task_struct *p,
						      int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_skip_migration_cpu(p, cpu);
	return false;
}

LUNAR_RUST_HELPER bool walt_lb_oem_can_migrate_task(struct task_struct *p,
						    int src_cpu, int dst_cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_can_migrate_task(p, src_cpu, dst_cpu);
	return true;
}

LUNAR_RUST_HELPER int walt_lb_oem_newidle_balance(struct rq *rq)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_newidle_balance(rq);
	return 0;
}

LUNAR_RUST_HELPER bool walt_lb_oem_skip_balance_task(struct task_struct *p,
						     int src_cpu,
						     struct rq *dst_rq)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_skip_balance_task(p, src_cpu, dst_rq);
	return false;
}

LUNAR_RUST_HELPER bool walt_lb_stop(int cpu)
{
	struct rq *rq = cpu_rq(cpu);

	return stop_one_cpu_nowait(cpu, stop_walt_lb_active_migration, rq,
				   &rq->active_balance_work);
}

LUNAR_RUST_HELPER void walt_lb_init_rotate_work(struct work_struct *work)
{
	INIT_WORK(work, walt_lb_rotate_work_func);
}

LUNAR_RUST_HELPER void walt_lb_queue_rotate_work(int cpu,
						 struct work_struct *work)
{
	queue_work_on(cpu, system_highpri_wq, work);
}

LUNAR_RUST_HELPER void walt_lb_init_csd(call_single_data_t *csd, int cpu)
{
	INIT_CSD(csd, walt_smp_newidle_balance, (void *)(unsigned long)cpu);
}

LUNAR_RUST_HELPER struct cpumask *walt_lb_group_span(struct sched_group *sg)
{
	return sched_group_span(sg);
}

/* sched_walt_oscillate() runs from an interrupt that set this CPU's irqtime start. */
LUNAR_RUST_HELPER u64 walt_lb_irq_start_time(void)
{
	return per_cpu(cpu_irqtime, raw_smp_processor_id()).irq_start_time;
}
#endif

#endif

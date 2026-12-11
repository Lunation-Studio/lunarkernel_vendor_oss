/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_MVP_H
#define LUNAR_SCHED_WALT_MVP_H

#include <linux/list.h>
#include <linux/sched.h>
#include <lunar/layout.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

/* The runqueue fields that the MVP queue reads under the runqueue lock. */
enum walt_mvp_layout {
	LUNAR_FIELD(MVP_RQ_CLOCK, rq, clock),
	LUNAR_FIELD(MVP_RQ_CLOCK_UPDATE_FLAGS, rq, clock_update_flags),
};

enum walt_mvp_abi {
	WALT_MVP_ABI_NOT_MVP = WALT_NOT_MVP,
	WALT_MVP_ABI_RTG = WALT_RTG_MVP,
	WALT_MVP_ABI_BINDER = WALT_BINDER_MVP,
	WALT_MVP_ABI_TASK_BOOST = WALT_TASK_BOOST_MVP,
	WALT_MVP_ABI_LL = WALT_LL_MVP,
	WALT_MVP_ABI_PIPELINE = WALT_PIPELINE_MVP,
	WALT_MVP_ABI_SLICE = WALT_MVP_SLICE,
	WALT_MVP_ABI_LIMIT = WALT_MVP_LIMIT,
	WALT_MVP_ABI_PROCFS_BIT = WALT_LOW_LATENCY_PROCFS_BIT,
	WALT_MVP_ABI_BINDER_BIT = WALT_LOW_LATENCY_BINDER_BIT,
	WALT_MVP_ABI_TRAILBLAZER_BIT = WALT_TRAILBLAZER_BIT,
	WALT_MVP_ABI_GIANT_BIT = WALT_GIANT_BIT,
	WALT_MVP_ABI_RQCF_UPDATED = RQCF_UPDATED,
	WALT_MVP_ABI_MAX_RT_PRIO = MAX_RT_PRIO,
};

void rust_do_trace_walt_cfs_deactivate_mvp_task(struct task_struct *p,
						struct walt_task_struct *wts,
						unsigned int limit);
void rust_do_trace_walt_cfs_mvp_pick_next(struct task_struct *p,
					  struct walt_task_struct *wts,
					  unsigned int limit);
void rust_do_trace_walt_cfs_mvp_wakeup_nopreempt(struct task_struct *p,
						 struct walt_task_struct *wts,
						 unsigned int limit);
void rust_do_trace_walt_cfs_mvp_wakeup_preempt(struct task_struct *p,
					       struct walt_task_struct *wts,
					       unsigned int limit);

#ifndef __BINDGEN__
#include "../trace.h"
#include "../walt_lunar_boost.h"

/* list_add(new, prev): links new after prev. */
LUNAR_RUST_HELPER void walt_mvp_list_add(struct list_head *new,
					 struct list_head *prev)
{
	list_add(new, prev);
}

LUNAR_RUST_HELPER void walt_mvp_list_del(struct list_head *entry)
{
	list_del(entry);
}

LUNAR_RUST_HELPER void walt_mvp_list_del_init(struct list_head *entry)
{
	list_del_init(entry);
}

/* Built-in WALT reports the MVP list to core/boost; Rust calls these only then. */
LUNAR_RUST_HELPER void walt_mvp_boost_grant(struct task_struct *p, int mvp_prio,
					    int walt_prio)
{
	walt_lunar_boost_mvp_grant(p, mvp_prio, walt_prio);
}

LUNAR_RUST_HELPER void walt_mvp_boost_drop(struct task_struct *p)
{
	walt_lunar_boost_mvp_drop(p);
}

/* walt_lockdep_assert_rq(rq, NULL); Rust calls it only with CONFIG_LOCKDEP. */
LUNAR_RUST_HELPER void walt_mvp_assert_rq(struct rq *rq)
{
	walt_lockdep_assert_rq(rq, NULL);
}

/* The report of walt_cfs_replace_next_task_fair() for a task it cannot pick. */
LUNAR_RUST_HELPER void walt_mvp_report_pick(struct rq *rq,
					    struct task_struct *p)
{
	/* checkpatch: allow AVOID_BUG: Keep the WALT pick diagnostic. */
	WALT_BUG(
		WALT_BUG_UPSTREAM, p,
		"picked %s(%d) on_cpu=%d on_rq=%d p->cpu=%d cpu_of(rq)=%d kthread=%d\n",
		p->comm, p->pid, p->on_cpu, p->on_rq, task_thread_info(p)->cpu,
		cpu_of(rq), (p->flags & PF_KTHREAD));
}

/* The checks of dec_rq_walt_stats(); Rust calls it once a count went negative. */
LUNAR_RUST_HELPER void walt_mvp_check_stats(struct walt_rq *wrq)
{
	/* checkpatch: allow AVOID_BUG: Keep the counter checks of dec_rq_walt_stats(). */
	BUG_ON(wrq->walt_stats.nr_big_tasks < 0);
	/* checkpatch: allow AVOID_BUG: Keep the counter checks of dec_rq_walt_stats(). */
	BUG_ON(wrq->walt_stats.nr_trailblazer_tasks < 0);
}

/* The OEM hooks exist only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls these only then. */
LUNAR_RUST_HELPER int walt_mvp_oem_task_priority(struct task_struct *p)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_task_priority(p);
	return WALT_NOT_MVP;
}

LUNAR_RUST_HELPER void
walt_mvp_oem_trace_enqueue_priority(struct task_struct *p, int *mvp_prio)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_trace_enqueue_priority(p, mvp_prio);
}

LUNAR_RUST_HELPER void walt_mvp_oem_check_preempt_wakeup(
	struct rq *rq, struct task_struct *p, bool *preempt, bool *nopreempt,
	int wake_flags, struct sched_entity *se, struct sched_entity *pse)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_check_preempt_wakeup(rq, p, preempt, nopreempt,
					      wake_flags, se, pse);
}

LUNAR_RUST_HELPER void
walt_mvp_oem_trace_privilege_state(struct rq *rq, bool *privilege_disable)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_trace_privilege_state(rq, privilege_disable);
}

LUNAR_RUST_HELPER void
walt_mvp_oem_replace_next_task_fair(struct rq *rq, struct task_struct **p,
				    bool *handled, struct task_struct *prev)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_replace_next_task_fair(rq, p, handled, prev);
}
#endif

#endif

// SPDX-License-Identifier: GPL-2.0-only

#include <linux/module.h>
#include <linux/sched.h>
#include <linux/sched/rt.h>
#include <linux/sched/types.h>
#include <trace/hooks/binder.h>
#include <uapi/linux/sched/types.h>
#include <../drivers/android/binder_internal.h>

#include "hooks.h"

static unsigned int prio_debug;
module_param(prio_debug, uint, 0644);

static void copy_comm(unsigned char *name, const struct task_struct *task)
{
	unsigned int index;

	static_assert(TASK_COMM_LEN == BINDER_PRIO_COMM_LEN);
	for (index = 0; index < TASK_COMM_LEN; index++)
		name[index] = READ_ONCE(task->comm[index]);
	name[TASK_COMM_LEN - 1] = 0;
}

static bool rt_policy(unsigned int policy)
{
	return policy == SCHED_FIFO || policy == SCHED_RR;
}

static void set_rt(struct task_struct *task, unsigned int policy, int prio)
{
	struct sched_param param = { .sched_priority = prio };

	sched_setscheduler_nocheck(task, policy | SCHED_RESET_ON_FORK, &param);
}

static void on_set_priority(void *unused, struct binder_transaction *txn,
			    struct task_struct *task)
{
	struct binder_prio_caller caller = {};
	struct task_struct *sender, *leader;
	struct binder_node *node;
	unsigned int policy;
	unsigned int prio;
	bool favored = false;

	if (!txn || !task || !txn->buffer || !txn->buffer->target_node)
		return;
	node = txn->buffer->target_node;
	policy = node->sched_policy;
	prio = node->min_priority;
	if (!(txn->flags & TF_ONE_WAY)) {
		rcu_read_lock();
		spin_lock(&txn->lock);
		sender = txn->from ? txn->from->task : NULL;
		if (sender && rt_policy(READ_ONCE(sender->policy))) {
			leader = READ_ONCE(sender->group_leader);
			copy_comm(caller.comm, sender);
			if (leader)
				copy_comm(caller.leader, leader);
			caller.main = sender->pid == sender->tgid;
			caller.has_target = txn->to_proc && txn->to_proc->tsk;
			if (caller.has_target)
				copy_comm(caller.target, txn->to_proc->tsk);
			favored = binder_prio_set(&caller);
		}
		spin_unlock(&txn->lock);
		rcu_read_unlock();
	}
	if (favored || (READ_ONCE(txn->android_vendor_data1) & 7)) {
		policy = SCHED_FIFO;
		prio = 98;
	}
	if (rt_policy(policy) && READ_ONCE(task->policy) != policy)
		set_rt(task, policy, MAX_RT_PRIO - 1 - prio);
}

static void on_trans(void *unused, struct binder_proc *target,
		     struct binder_proc *proc, struct binder_thread *thread,
		     struct binder_transaction_data *data)
{
	unsigned char comm[TASK_COMM_LEN];
	struct binder_priority fifo = { .sched_policy = SCHED_FIFO,
					.prio = 98 };
	struct binder_transaction *stack;
	bool synchronous;

	if (!target || !target->tsk || !proc || !thread || !data)
		return;
	copy_comm(comm, target->tsk);
	if (!binder_prio_trans(comm))
		return;
	spin_lock(&proc->inner_lock);
	stack = thread->transaction_stack;
	synchronous = stack && !(stack->flags & TF_ONE_WAY);
	spin_unlock(&proc->inner_lock);
	if (synchronous)
		WRITE_ONCE(target->default_priority, fifo);
}

static void on_init(void *unused, struct binder_transaction *txn)
{
	unsigned char comm[TASK_COMM_LEN];
	u64 tag;

	if (!txn)
		return;
	copy_comm(comm, current);
	tag = binder_prio_tag(comm);
	if (!tag)
		return;
	txn->android_vendor_data1 |= tag;
	if (unlikely(READ_ONCE(prio_debug)))
		pr_info("Binder transaction tagged: comm=%s, tag=%llu\n", comm,
			txn->android_vendor_data1);
}

static void on_entry(void *unused, struct task_struct *caller,
		     struct task_struct *receiver, struct task_struct *thread,
		     int debug_id, struct binder_transaction *txn, bool pending)
{
	struct binder_transaction *parent;

	if (!txn || (txn->flags & TF_ONE_WAY))
		return;
	parent = txn->from_parent;
	if (parent)
		WRITE_ONCE(txn->android_vendor_data1,
			   READ_ONCE(parent->android_vendor_data1));
}

static void on_finish(void *unused, struct binder_proc *proc,
		      struct binder_transaction *txn,
		      struct task_struct *thread, bool pending, bool sync)
{
	struct binder_prio_caller caller = {};
	unsigned int policy = READ_ONCE(current->policy);
	struct task_struct *leader;
	int prio;

	if (sync || !rt_policy(policy) || !thread || !proc || !proc->tsk)
		return;
	rcu_read_lock();
	leader = READ_ONCE(current->group_leader);
	if (leader)
		copy_comm(caller.leader, leader);
	rcu_read_unlock();
	copy_comm(caller.comm, current);
	copy_comm(caller.target, proc->tsk);
	if (!binder_prio_finish(&caller))
		return;
	prio = MAX_RT_PRIO - 1 - READ_ONCE(current->prio);
	if (policy != READ_ONCE(thread->policy) ||
	    prio != READ_ONCE(thread->prio))
		set_rt(thread, SCHED_FIFO, prio);
}

int binder_prio_register(void)
{
	int ret;

	ret = register_trace_android_vh_binder_set_priority(on_set_priority,
							    NULL);
	if (ret)
		return ret;
	ret = register_trace_android_vh_binder_trans(on_trans, NULL);
	if (ret)
		goto undo_priority;
	ret = register_trace_android_vh_binder_transaction_init(on_init, NULL);
	if (ret)
		goto undo_trans;
	ret = register_trace_android_vh_binder_proc_transaction(on_entry, NULL);
	if (ret)
		goto undo_init;
	ret = register_trace_android_vh_binder_proc_transaction_finish(
		on_finish, NULL);
	if (!ret)
		return 0;
	unregister_trace_android_vh_binder_proc_transaction(on_entry, NULL);
undo_init:
	unregister_trace_android_vh_binder_transaction_init(on_init, NULL);
undo_trans:
	unregister_trace_android_vh_binder_trans(on_trans, NULL);
undo_priority:
	unregister_trace_android_vh_binder_set_priority(on_set_priority, NULL);
	tracepoint_synchronize_unregister();
	return ret;
}

void binder_prio_unregister(void)
{
	unregister_trace_android_vh_binder_proc_transaction_finish(on_finish,
								   NULL);
	unregister_trace_android_vh_binder_proc_transaction(on_entry, NULL);
	unregister_trace_android_vh_binder_transaction_init(on_init, NULL);
	unregister_trace_android_vh_binder_trans(on_trans, NULL);
	unregister_trace_android_vh_binder_set_priority(on_set_priority, NULL);
	tracepoint_synchronize_unregister();
	pr_info("binder_prio: module exit!");
}

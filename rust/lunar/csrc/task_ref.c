// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/cred.h>
#include <linux/export.h>
#include <linux/pid.h>
#include <linux/pid_namespace.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <linux/sched/user.h>

#include "task_ref.h"

struct task_struct *lunar_rust_helper_tryget_task_struct(struct task_struct *t)
{
	return tryget_task_struct(t);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_tryget_task_struct);

struct user_struct *lunar_rust_helper_user_get_from_task(struct task_struct *p)
{
	struct user_struct *user;

	rcu_read_lock();
	user = get_uid(__task_cred(p)->user);
	rcu_read_unlock();
	return user;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_user_get_from_task);

struct task_struct *lunar_rust_helper_task_by_vpid(int nr)
{
	struct pid_namespace *ns = task_active_pid_ns(current);

	return ns ? find_task_by_pid_ns(nr, ns) : NULL;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_task_by_vpid);

struct pid *lunar_rust_helper_pid_by_vpid(int nr)
{
	struct pid_namespace *ns = task_active_pid_ns(current);

	return ns ? find_pid_ns(nr, ns) : NULL;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_pid_by_vpid);

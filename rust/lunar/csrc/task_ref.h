/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Reference helpers of lunar::task, built on both branches. A separate
 * translation unit, so that the DWARF and CRCs of the other helper exports
 * stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_TASK_REF_H
#define LUNAR_RUST_LUNAR_CSRC_TASK_REF_H

struct pid;
struct task_struct;
struct user_struct;

/*
 * linux/sched.h: find_task_by_vpid(), and linux/pid.h: find_vpid(), that
 * return NULL instead of dereferencing a NULL namespace once current has
 * been reaped (an exiting thread after release_task(), as in the kernel
 * crate's CurrentTask::active_pid_ns()). Under rcu_read_lock().
 */
struct task_struct *lunar_rust_helper_task_by_vpid(int nr);
struct pid *lunar_rust_helper_pid_by_vpid(int nr);

/*
 * linux/sched/task.h: tryget_task_struct(). The caller keeps the task
 * allocated (RCU read lock or a borrow); returns the task with one more
 * reference, or NULL once its last reference is gone.
 */
struct task_struct *lunar_rust_helper_tryget_task_struct(struct task_struct *t);

/*
 * linux/cred.h: get_uid(__task_cred(p)->user) under rcu_read_lock(). The
 * caller keeps the task allocated; returns the real user with one reference
 * that free_uid() drops. Any context.
 */
struct user_struct *lunar_rust_helper_user_get_from_task(struct task_struct *p);

#endif

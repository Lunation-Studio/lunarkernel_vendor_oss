/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Task I/O accounting and state helpers of lunar::task, built on both
 * branches. A separate translation unit, so that the DWARF and CRCs of the
 * other helper exports stay as they are. Every function is exported GPL-only
 * as lunar_rust_helper_<name>; bindgen strips the prefix.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_TASK_IO_H
#define LUNAR_RUST_LUNAR_CSRC_TASK_IO_H

struct task_io_accounting;
struct task_struct;

/*
 * The I/O accounting of the whole thread group of p, as /proc/<pid>/io
 * sums it (fs/proc/base.c do_io_accounting()): the signal's counters of
 * the threads that exited plus each live thread's, read with READ_ONCE()
 * under signal->stats_lock (read_seqbegin_or_lock_irqsave(), retried
 * once under the lock). The caller holds rcu_read_lock(), which keeps
 * the thread list and the signal_struct of p allocated; the fields that
 * the kernel configuration leaves out are not written.
 */
void lunar_rust_helper_task_io(struct task_struct *p,
			       struct task_io_accounting *out);

/* linux/sched.h: task_state_to_char(). The caller keeps p allocated. */
char lunar_rust_helper_task_state_char(struct task_struct *p);

#endif

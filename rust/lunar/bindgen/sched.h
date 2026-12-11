/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Bindgen input only: never include this in a legacy helpers translation unit.
 *
 * The runqueue stays opaque in the bindings (it would pull cfs_rq, rt_rq,
 * dl_rq, root_domain and more into them). The fields that lunar::sched reads
 * are located by Clang here instead: each read field has its offset and size,
 * and the Rust getters assert the size of the type they read.
 */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_SCHED_H
#define LUNAR_RUST_LUNAR_BINDGEN_SCHED_H

#include <../kernel/sched/sched.h>

enum lunar_rq_layout {
	LUNAR_RQ_NR_RUNNING = offsetof(struct rq, nr_running),
	LUNAR_RQ_NR_RUNNING_SIZE = sizeof_field(struct rq, nr_running),
	/* h_nr_running before 6.14; on 6.12 a KABI union keeps both names. */
	LUNAR_RQ_CFS_H_NR_QUEUED = offsetof(struct rq, cfs.h_nr_queued),
	LUNAR_RQ_CFS_H_NR_QUEUED_SIZE =
		sizeof_field(struct rq, cfs.h_nr_queued),
	LUNAR_RQ_RT_NR_RUNNING = offsetof(struct rq, rt.rt_nr_running),
	LUNAR_RQ_RT_NR_RUNNING_SIZE = sizeof_field(struct rq, rt.rt_nr_running),
	LUNAR_RQ_CURR = offsetof(struct rq, curr),
	LUNAR_RQ_CURR_SIZE = sizeof_field(struct rq, curr),
	LUNAR_RQ_CPU_CAPACITY = offsetof(struct rq, cpu_capacity),
	LUNAR_RQ_CPU_CAPACITY_SIZE = sizeof_field(struct rq, cpu_capacity),
	LUNAR_RQ_CPU = offsetof(struct rq, cpu),
	LUNAR_RQ_CPU_SIZE = sizeof_field(struct rq, cpu),
	LUNAR_RQ_CFS_TASKS = offsetof(struct rq, cfs_tasks),
	LUNAR_RQ_CFS_TASKS_SIZE = sizeof_field(struct rq, cfs_tasks),
};

/* The values of task_struct.on_rq other than 0. */
enum lunar_task_on_rq {
	LUNAR_TASK_ON_RQ_QUEUED = TASK_ON_RQ_QUEUED,
	LUNAR_TASK_ON_RQ_MIGRATING = TASK_ON_RQ_MIGRATING,
};

#endif /* LUNAR_RUST_LUNAR_BINDGEN_SCHED_H */

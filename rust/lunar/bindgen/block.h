/* SPDX-License-Identifier: GPL-2.0 */
/* The kernel bindings forward-declare elevator_queue and leave its contents private. */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_BLOCK_H
#define LUNAR_RUST_LUNAR_BINDGEN_BLOCK_H

#include <../block/blk-cgroup.h>
#include <../block/blk-mq-sched.h>

enum lunar_block_layout {
	LUNAR_BLOCK_ELEVATOR_DATA =
		offsetof(struct elevator_queue, elevator_data),
	LUNAR_BLOCK_ELEVATOR_KOBJ = offsetof(struct elevator_queue, kobj),
	LUNAR_BLOCK_MERGE_ENUM_SIZE = sizeof(enum elv_merge),
};

#endif

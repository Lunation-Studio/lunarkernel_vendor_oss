/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Private block layer inlines behind lunar::block, built on both branches. A
 * separate translation unit, so that the DWARF and CRCs of the other helper
 * exports stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix. Each helper runs
 * exactly the kernel primitive that its comment names.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_BLOCK_EXT_H
#define LUNAR_RUST_LUNAR_CSRC_BLOCK_EXT_H

#include <linux/blk_types.h>
#include <linux/types.h>
#include <linux/version.h>

struct request;
struct request_queue;

/* block/blk.h: rq_mergeable(). The caller keeps the request live. */
bool lunar_rust_helper_block_rq_mergeable(struct request *rq);

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
/* block/blk-mq-sched.h: blk_mq_is_sync_read(). */
bool lunar_rust_helper_block_is_sync_read(blk_opf_t opf);
/*
 * block/blk-mq-sched.h: blk_mq_set_min_shallow_depth(). The caller has
 * installed the scheduler tags of every hardware context and keeps them.
 */
void lunar_rust_helper_block_set_min_shallow_depth(struct request_queue *q,
						   unsigned int depth);
#endif

#endif /* LUNAR_RUST_LUNAR_CSRC_BLOCK_EXT_H */

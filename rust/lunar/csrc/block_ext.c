// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/blk-mq.h>
#include <linux/export.h>

#include <../block/blk-mq-sched.h>
#include <../block/blk.h>

#include "block_ext.h"

bool lunar_rust_helper_block_rq_mergeable(struct request *rq)
{
	return rq_mergeable(rq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_rq_mergeable);

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
bool lunar_rust_helper_block_is_sync_read(blk_opf_t opf)
{
	return blk_mq_is_sync_read(opf);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_is_sync_read);

void lunar_rust_helper_block_set_min_shallow_depth(struct request_queue *q,
						   unsigned int depth)
{
	blk_mq_set_min_shallow_depth(q, depth);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_set_min_shallow_depth);
#endif

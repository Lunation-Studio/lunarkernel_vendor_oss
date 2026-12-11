/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_OEMS_XIAOMI_BLOCK_CPQ_BINDINGS_H
#define LUNAR_OEMS_XIAOMI_BLOCK_CPQ_BINDINGS_H

#include <../block/blk-cgroup.h>
#include <../block/blk-mq-sched.h>

#include "../cpq_oem_hooks.h"

enum cpq_layout {
	CPQ_BLKCG_CSS = offsetof(struct blkcg, css),
	CPQ_BLKCG_LOCK = offsetof(struct blkcg, lock),
	CPQ_BLKCG_LIST = offsetof(struct blkcg, blkg_list),
	CPQ_BLKCG_CPD = offsetof(struct blkcg, cpd),
	CPQ_BLKG_CG = offsetof(struct blkcg_gq, blkcg),
	CPQ_BLKG_NODE = offsetof(struct blkcg_gq, blkcg_node),
	CPQ_BLKG_PD = offsetof(struct blkcg_gq, pd),
	CPQ_BLKCG_MAX = BLKCG_MAX_POLS,
	CPQ_PD_SIZE = sizeof(struct blkg_policy_data),
	CPQ_CPD_SIZE = sizeof(struct blkcg_policy_data),
	CPQ_RQ_SIZE = sizeof(struct request),
	CPQ_RQ_FIFO = offsetof(struct request, fifo_time),
	CPQ_RQ_LIST = offsetof(struct request, queuelist),
	CPQ_RQ_RB = offsetof(struct request, rb_node),
	CPQ_RQ_PRIVATE = offsetof(struct request, elv.priv),
	CPQ_BIO_BLKG = offsetof(struct bio, bi_blkg),
	CPQ_LIST_SIZE = sizeof(struct list_head),
	CPQ_ROOT_SIZE = sizeof(struct rb_root),
};

#endif

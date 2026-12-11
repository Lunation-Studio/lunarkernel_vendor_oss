/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_DEBUGFS_H
#define LUNAR_SCHED_WALT_DEBUGFS_H

#include <linux/debugfs.h>

#include "../walt.h"

static_assert(sizeof(struct walt_sched_cluster) == 0x208);
static_assert(__alignof__(struct walt_sched_cluster) == 8);
static_assert(offsetof(struct walt_sched_cluster, smart_freq_info) == 0x1e0);
static_assert(sizeof(struct smart_freq_cluster_info) == 0x1a0);
static_assert(__alignof__(struct smart_freq_cluster_info) == 8);
static_assert(offsetof(struct smart_freq_cluster_info, cluster_active_reason) ==
	      4);

void walt_register_debugfs_rust(void);

#endif

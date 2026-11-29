/* SPDX-License-Identifier: GPL-2.0 */
/* Bindgen input only: never include this in a legacy helpers translation unit. */
#include <linux/mm.h>
#include <linux/pagemap.h>
#include <linux/tracepoint.h>
#include <trace/hooks/mm.h>
#include <trace/hooks/vmscan.h>
#include <trace/hooks/cpuinfo.h>
#include <../mm/internal.h>
#include "../csrc/hooks.h"

/* Check every field-read layout against Clang, including embedded types. */
enum lunar_hook_layout {
	LUNAR_LAYOUT_RACTL_SIZE = sizeof(struct readahead_control),
	LUNAR_LAYOUT_RACTL_RA = offsetof(struct readahead_control, ra),
	LUNAR_LAYOUT_RACTL_MAPPING =
		offsetof(struct readahead_control, mapping),
	LUNAR_LAYOUT_RA_SIZE = sizeof(struct file_ra_state),
	LUNAR_LAYOUT_RA_PAGES = offsetof(struct file_ra_state, ra_pages),
	LUNAR_LAYOUT_MAPPING_SIZE = sizeof(struct address_space),
	LUNAR_LAYOUT_MAPPING_HOST = offsetof(struct address_space, host),
	LUNAR_LAYOUT_INODE_SIZE = sizeof(struct inode),
	LUNAR_LAYOUT_INODE_SB = offsetof(struct inode, i_sb),
	LUNAR_LAYOUT_SB_SIZE = sizeof(struct super_block),
	LUNAR_LAYOUT_SB_MAGIC = offsetof(struct super_block, s_magic),
};

#include <trace/hooks/blk.h>
#include <trace/hooks/wqlockup.h>
#include <trace/hooks/sched.h>
#include "../csrc/task_context.h"
struct rq;
struct walt_related_thread_group;

#include <trace/hooks/cpufreq.h>
#include <trace/hooks/cgroup.h>
#include <trace/hooks/fpsimd.h>
#include <trace/hooks/binder.h>
#include <trace/hooks/dtask.h>

/* SPDX-License-Identifier: GPL-2.0 */
/* Bindgen input only: never include this in a legacy helpers translation unit. */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_HOOKS_BINDINGS_H
#define LUNAR_RUST_LUNAR_BINDGEN_HOOKS_BINDINGS_H

#include <linux/mm.h>
#include <linux/pagemap.h>
#include <linux/tracepoint.h>
#include <linux/version.h>
#include <trace/hooks/mm.h>
#include <trace/hooks/vmscan.h>
#include <trace/hooks/cpuinfo.h>
/* LunarKernel's own hooks, which core/hooks installs */
#ifdef CONFIG_LUNAR_CORE_HOOKS
#include <trace/hooks/lunar.h>
#endif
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
#ifdef CONFIG_ANDROID_BINDER_IPC
#include <../drivers/android/binder_internal.h>
#endif
#include <trace/hooks/dtask.h>
#include <trace/events/power.h>
#include <trace/events/sched.h>
#include <linux/pm_qos.h>
#include <trace/hooks/power.h>
#include <trace/hooks/cpuidle.h>
#include <trace/hooks/preemptirq.h>

#include <trace/events/block.h>
#include <trace/hooks/ufshcd.h>
#include <scsi/scsi_proto.h>

/* The SCSI operation codes behind lunar::block::ufs::Command::data_op(). */
enum lunar_scsi_op {
	LUNAR_SCSI_READ_6 = READ_6,
	LUNAR_SCSI_READ_10 = READ_10,
	LUNAR_SCSI_READ_16 = READ_16,
	LUNAR_SCSI_WRITE_6 = WRITE_6,
	LUNAR_SCSI_WRITE_10 = WRITE_10,
	LUNAR_SCSI_WRITE_16 = WRITE_16,
};

/*
 * vmlinux defines the f2fs trace events only when f2fs is built in; the
 * getters of lunar::hooks::tracepoints take their addresses there.
 */
#if IS_BUILTIN(CONFIG_F2FS_FS)
#include <linux/f2fs_fs.h>
#include <../fs/f2fs/f2fs.h>
#include <../fs/f2fs/segment.h>
#include <trace/events/f2fs.h>

enum lunar_f2fs {
	LUNAR_F2FS_BG_GC = BG_GC,
	LUNAR_F2FS_FG_GC = FG_GC,
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	LUNAR_F2FS_CP_PHASE_START_BLOCK_OPS = CP_PHASE_START_BLOCK_OPS,
	LUNAR_F2FS_CP_PHASE_FINISH_BLOCK_OPS = CP_PHASE_FINISH_BLOCK_OPS,
	LUNAR_F2FS_CP_PHASE_FINISH_CHECKPOINT = CP_PHASE_FINISH_CHECKPOINT,
#endif
};
#endif

#endif

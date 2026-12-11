/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The glue entries of binder_gki.
 * The glue unit needs complete types to preserve the export CRCs.
 * In particular, binder_internal.h defines struct binder_proc for the
 * reset_isfrozen() prototype.
 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_BINDER_GKI_BINDER_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_BINDER_GKI_BINDER_H

#include <linux/cgroup.h>
#include <linux/cred.h>
#include <linux/freezer.h>
#include <linux/kernel.h>
#include <linux/lockdep.h>
#include <linux/module.h>
#include <linux/preempt.h>
#include <linux/sched/task.h>
#include <linux/srcu.h>
#include <linux/uaccess.h>
#include <trace/hooks/binder.h>

#include <../drivers/android/binder_internal.h>

#include "../../common/callbacks.h"
#include "../../common/abi.h"
#include "../../common/srcu.h"

void oem_register_binder_hook(struct oem_binder_hook *set);
void oem_unregister_binder_hook(const struct oem_binder_hook *set);
void query_binder_app_stat(int uid);
/* The int uid matches the kCFI type hash of the stock prototype. */
int reset_isfrozen(int uid, int pid, int tid, struct binder_proc *proc);
/* Internal: caller pins target_proc and holds neither Binder inner lock. */
int millet_reset_isfrozen_pinned(u32 uid, int pid, int tid,
				 struct binder_proc *proc);

/* Indirect callers that the generated glue defines (lunar::indirect_call!). */
void bg_call_send(millet_oem_send callback, struct task_struct *dst,
		  struct task_struct *src, int tid, bool oneway, int code);
void bg_call_trans(millet_oem_trans callback, struct task_struct *dst,
		   struct task_struct *src, int tid, bool oneway, int code,
		   struct binder_proc *proc);
void bg_call_query(millet_oem_query callback, int uid, struct task_struct *task,
		   int tid, int pid, int reason);

#endif

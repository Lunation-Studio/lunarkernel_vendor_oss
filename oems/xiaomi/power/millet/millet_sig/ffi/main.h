/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The glue entries of millet_sig.
 * These headers give the glue unit the complete types it needs to
 * preserve the export CRCs.
 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_SIG_MAIN_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_SIG_MAIN_H

#include <linux/cgroup.h>
#include <linux/cred.h>
#include <linux/freezer.h>
#include <linux/sched/task.h>
#include <trace/hooks/signal.h>

#include "../../common/abi.h"

void millet_sig(void *data, int sig, struct task_struct *killer,
		struct task_struct *dst);

int ms_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void ms_init_rust(struct millet_sock *sock);

/* Trampolines that the generated glue defines (#[lunar::c_fn]). */
int ms_send(struct task_struct *t, struct millet_data *d,
	    struct millet_sock *s);
void ms_init(struct millet_sock *s);

/* The vendor hook bridge (#[lunar::hook]). */
void millet_signal(void *data, int sig, struct task_struct *killer,
		   struct task_struct *dst);

#endif

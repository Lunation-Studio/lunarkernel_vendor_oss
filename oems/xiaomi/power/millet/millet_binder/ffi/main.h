/* SPDX-License-Identifier: GPL-2.0 */
/* The glue entries of millet_binder. */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_BINDER_MAIN_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_BINDER_MAIN_H

#include "../../common/abi.h"

void mb_overflow_rust(struct task_struct *dst, struct task_struct *src, int tid,
		      bool oneway, int code);
void mb_reply_rust(struct task_struct *dst, struct task_struct *src, int tid,
		   bool oneway, int code);
void mb_wait_rust(struct task_struct *dst, struct task_struct *src, int tid,
		  bool oneway, int code);
void mb_transaction_rust(struct task_struct *dst, struct task_struct *src,
			 int tid, bool oneway, int code,
			 struct binder_proc *proc);
void mb_query_rust(int uid, struct task_struct *task, int tid, int pid,
		   int reason);
int mb_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
int mb_stat_send_rust(struct task_struct *task, struct millet_data *data,
		      struct millet_sock *sock);
void mb_init_rust(struct millet_sock *sock);
void mb_stat_init_rust(struct millet_sock *sock);

/* Trampolines that the generated glue defines (#[lunar::c_fn]). */
void mb_overflow(struct task_struct *d, struct task_struct *s, int t, bool o,
		 int c);
void mb_reply(struct task_struct *d, struct task_struct *s, int t, bool o,
	      int c);
void mb_wait(struct task_struct *d, struct task_struct *s, int t, bool o,
	     int c);
void mb_transaction(struct task_struct *d, struct task_struct *s, int t, bool o,
		    int c, struct binder_proc *p);
void mb_query(int u, struct task_struct *t, int tid, int pid,
	      enum BINDER_STAT r);
int mb_send(struct task_struct *t, struct millet_data *d,
	    struct millet_sock *s);
int mb_stat_send(struct task_struct *t, struct millet_data *d,
		 struct millet_sock *s);
void mb_init(struct millet_sock *s);
void mb_stat_init(struct millet_sock *s);

#endif

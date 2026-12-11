/* SPDX-License-Identifier: GPL-2.0 */
/*
 * The glue entries of millet_core.
 * These headers give the glue unit the complete types it needs to
 * preserve the export CRCs.
 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_CORE_MAIN_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_MILLET_CORE_MAIN_H

#include <linux/kernel.h>
#include <linux/ktime.h>
#include <linux/module.h>
#include <linux/moduleparam.h>
#include <linux/netlink.h>
#include <linux/proc_fs.h>
#include <linux/seq_file.h>
#include <linux/skbuff.h>
#include <linux/slab.h>
#include <linux/srcu.h>
#include <linux/uaccess.h>
#include <net/net_namespace.h>
#include <net/netlink.h>
#include <net/sock.h>

#include "../../common/abi.h"

int register_millet_hook(int type, recv_hook recv, send_hook send,
			 init_hook init);
int unregister_millet_hook(int type);
void millet_remove_hooks(int type, recv_hook recv, send_hook send,
			 init_hook init);
int init_millet_subsystem(int type);
/*
 * The stock prototypes below were matched by their kCFI type hashes: the
 * enum tag of millet_sendmsg and the non-const separator of the show
 * functions are part of those hashes.
 */
enum MILLET_TYPE { MILLET_TYPE_UNUSED };
int millet_sendmsg(enum MILLET_TYPE type, struct task_struct *task,
		   struct millet_data *data);
int millet_sendto_user(struct task_struct *task, struct millet_data *data,
		       struct millet_sock *sock);
int core_uid_hash_add(u32 uid);
int core_uid_hash_del(u32 uid);
int core_uid_hash_find(u32 uid);
void core_uid_hash_clear(void);
int uid_rec_hash_find(u32 uid);
int uid_rec_hash_add(u32 uid);
int uid_rec_hash_del(u32 uid);
int uid_rec_hash_find_and_clear(u32 uid);
void uid_rec_hash_clear(void);
struct seq_file;
void uid_rec_hash_show(struct seq_file *seq, char *sep);
void core_uid_hash_show(struct seq_file *seq, char *sep);
extern int freezebinder_enable;
extern unsigned int millet_debug;
extern unsigned int frozen_uid_min;
extern unsigned long binder_warn_ahead_space;
extern bool millet_binder_switch;
extern u32 core_black_pid_rec[10];
extern u32 core_black_uid_rec[10];

/* Indirect callers that the generated glue defines (lunar::indirect_call!). */
void mc_call_recv(recv_hook fn, struct millet_userconf *conf);
int mc_call_send(send_hook fn, struct task_struct *task,
		 struct millet_data *data, struct millet_sock *sock);
void mc_call_init(init_hook fn, struct millet_sock *sock);

#endif

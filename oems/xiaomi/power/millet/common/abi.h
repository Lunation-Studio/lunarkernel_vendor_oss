/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_ABI_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_ABI_H

#include <linux/atomic.h>
#include <linux/build_bug.h>
#include <linux/sched.h>
#include <linux/spinlock.h>
#include <linux/types.h>

#include "callbacks.h"

/* Explicit padding is transmitted, including the unused tail of the union. */
struct millet_data {
	int owner, monitor, msg_type;
	u32 pad0;
	u64 src_port, dst_port;
	int uid;
	u32 pad1;
	u64 sec;
	s64 nsec;
	u64 pri[6];
	union {
		struct {
			struct task_struct *caller_task, *killed_task;
			int killed_pid, reason;
		} sig;
		struct {
			struct task_struct *src_task, *dst_task;
			int caller_uid, caller_pid, caller_tid, dst_pid;
			u8 oneway;
			u8 pad[3];
			u32 code;
		} trans;
		struct {
			struct task_struct *task;
			int pid, tid, reason;
		} stat;
		struct {
			int pkg_owner, owner_pid;
		} pkg;
		u8 bytes[40];
	} priv;
};

struct millet_userconf {
	int owner, msg_type;
	u64 src_port, dst_port, pri[6];
	union {
		struct {
			int cmd, uid;
		} pkg;
		int uid;
		u64 data;
	} priv;
};

struct millet_sock;

struct millet_mod {
	int id, monitor;
	atomic_t port, loop_init;
	recv_hook recv_from;
	send_hook send_to;
	init_hook init;
	/* Serializes the counters and runtime below. */
	spinlock_t lock;
	u64 send_suc, send_fail, runtime;
	char name[32];
	void *priv;
	atomic_t has_init;
};

struct millet_sock {
	struct sock *sock;
	struct millet_mod mod[7];
};

/* This is specifically the arm64 production r73 ABI used by the stock .ko.
 * A debug-spinlock kernel cannot load those binaries with matching layouts.
 */
static_assert(sizeof(void *) == 8);
static_assert(sizeof(spinlock_t) == 4);
static_assert(sizeof(struct millet_data) == 144);
static_assert(offsetof(struct millet_data, pri) == 0x38);
static_assert(offsetof(struct millet_data, priv) == 0x68);
static_assert(offsetof(struct millet_data, priv.trans.code) == 0x8c);
static_assert(sizeof(struct millet_userconf) == 80);
static_assert(offsetof(struct millet_userconf, priv) == 0x48);
static_assert(sizeof(struct millet_mod) == 120);
static_assert(sizeof(struct millet_sock) == 0x350);

struct binder_proc;
struct oem_binder_hook {
	unsigned long threshold, space;
	millet_oem_send overflow, reply;
	millet_oem_trans transaction;
	millet_oem_send wait;
	millet_oem_query query;
};

static_assert(sizeof(struct oem_binder_hook) == 56);

#endif

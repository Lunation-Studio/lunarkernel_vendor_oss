/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_MILLET_ABI_H
#define LUNAR_MILLET_ABI_H

#include <linux/atomic.h>
#include <linux/build_bug.h>
#include <linux/sched.h>
#include <linux/spinlock.h>
#include <linux/types.h>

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
typedef void (*recv_hook)(void *, unsigned int);
typedef int (*send_hook)(struct task_struct *, struct millet_data *,
			 struct millet_sock *);
typedef void (*init_hook)(struct millet_sock *);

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

int register_millet_hook(int type, recv_hook recv, send_hook send,
			 init_hook init);
int unregister_millet_hook(int type);
void millet_remove_hooks(int type, recv_hook recv, send_hook send,
			 init_hook init);
int init_millet_subsystem(int type);
/*
 * The stock prototypes below were matched by their kCFI type hashes: the
 * enum tag of millet_sendmsg, the non-const separator of the show functions
 * and the int uid of reset_isfrozen are part of those hashes.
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
void millet_sig(void *data, int sig, struct task_struct *killer,
		struct task_struct *dst);
extern int freezebinder_enable;
extern unsigned int millet_debug, frozen_uid_min;
extern unsigned long binder_warn_ahead_space;
extern bool millet_binder_switch;
extern u32 core_black_pid_rec[10], core_black_uid_rec[10];

struct binder_proc;
typedef void (*millet_oem_send)(struct task_struct *, struct task_struct *, int,
				bool, int);
typedef void (*millet_oem_trans)(struct task_struct *, struct task_struct *,
				 int, bool, int, struct binder_proc *);
enum BINDER_STAT {
	BINDER_IN_IDLE,
	BINDER_IN_BUSY,
	BINDER_THREAD_IN_BUSY,
	BINDER_PROC_IN_BUSY,
	BINDER_IN_TRANSACTION,
	BINDER_ST_NUM
};

typedef void (*millet_oem_query)(int, struct task_struct *, int, int,
				 enum BINDER_STAT);
struct oem_binder_hook {
	unsigned long threshold, space;
	millet_oem_send overflow, reply;
	millet_oem_trans transaction;
	millet_oem_send wait;
	millet_oem_query query;
};

static_assert(sizeof(struct oem_binder_hook) == 56);
void oem_register_binder_hook(struct oem_binder_hook *set);
void oem_unregister_binder_hook(const struct oem_binder_hook *set);
void query_binder_app_stat(int uid);
int reset_isfrozen(int uid, int pid, int tid, struct binder_proc *proc);
/* Internal: caller pins target_proc and holds neither Binder inner lock. */
int millet_reset_isfrozen_pinned(u32 uid, int pid, int tid,
				 struct binder_proc *proc);
int find_and_clear_piduid(u32 srcuid, struct task_struct *src, u32 dstuid);

void mb_event(int kind, struct task_struct *dst, struct task_struct *src,
	      int tid, bool oneway, int code);
void mb_transaction_rust(struct task_struct *dst, struct task_struct *src,
			 int tid, bool oneway, int code,
			 struct binder_proc *proc);
void mb_query_rust(int uid, struct task_struct *task, int tid, int pid,
		   int reason);
int mb_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
int mb_stat_send_rust(struct task_struct *task, struct millet_data *data,
		      struct millet_sock *sock);
void mb_init_rust(struct millet_sock *sock, int kind);

int mh_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void mh_init_rust(struct millet_sock *sock);

int mp_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void mp_init_rust(struct millet_sock *sock);

int ms_send_rust(struct task_struct *task, struct millet_data *data,
		 struct millet_sock *sock);
void ms_init_rust(struct millet_sock *sock);

#endif

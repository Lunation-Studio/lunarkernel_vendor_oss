/* SPDX-License-Identifier: GPL-2.0 */

#ifndef LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_CALLBACKS_H
#define LUNAR_OEMS_XIAOMI_POWER_MILLET_COMMON_CALLBACKS_H

#include <linux/types.h>

struct binder_proc;
struct millet_data;
struct millet_sock;
struct task_struct;

typedef void (*recv_hook)(void *, unsigned int);
typedef int (*send_hook)(struct task_struct *, struct millet_data *,
			 struct millet_sock *);
typedef void (*init_hook)(struct millet_sock *);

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

#endif

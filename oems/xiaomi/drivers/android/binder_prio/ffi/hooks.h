/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_BINDER_PRIO_HOOKS_H
#define LUNAR_BINDER_PRIO_HOOKS_H

#include <linux/types.h>

#define BINDER_PRIO_COMM_LEN 16

struct binder_prio_caller {
	unsigned char comm[BINDER_PRIO_COMM_LEN];
	unsigned char leader[BINDER_PRIO_COMM_LEN];
	unsigned char target[BINDER_PRIO_COMM_LEN];
	bool has_target;
	bool main;
};

int binder_prio_register(void);
void binder_prio_unregister(void);
unsigned long long binder_prio_tag(const unsigned char *comm);
bool binder_prio_set(const struct binder_prio_caller *caller);
bool binder_prio_trans(const unsigned char *comm);
bool binder_prio_finish(const struct binder_prio_caller *caller);

#endif

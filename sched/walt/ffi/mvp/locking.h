/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_MVP_LOCKING_H
#define LUNAR_SCHED_WALT_MVP_LOCKING_H

#include <linux/list.h>
#include <linux/mutex.h>
#include <lunar/rust/helper.h>

#include "../../walt.h"

#ifndef __BINDGEN__
#include <../kernel/locking/mutex.h>

LUNAR_RUST_HELPER bool walt_mvp_task_is_mvp(struct task_struct *p)
{
	struct walt_task_struct *wts =
		(struct walt_task_struct *)android_task_vendor_data(p);

	return is_mvp(wts);
}

/* The task of the waiter whose list node is entry. */
LUNAR_RUST_HELPER struct task_struct *
walt_mvp_waiter_task(struct list_head *entry)
{
	return list_entry(entry, struct mutex_waiter, list)->task;
}

/* Links waiter before the waiter whose list node is entry. */
LUNAR_RUST_HELPER void walt_mvp_waiter_add(struct mutex_waiter *waiter,
					   struct list_head *entry)
{
	list_add(&waiter->list, entry->prev);
}

/* The OEM hook exists only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls this only then. */
LUNAR_RUST_HELPER void walt_mvp_oem_waiter(struct mutex *lock,
					   struct mutex_waiter *waiter,
					   struct list_head *list,
					   bool *already_on_list)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_mutex_waiter(lock, waiter, list, already_on_list);
}
#endif

#endif

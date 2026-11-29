// SPDX-License-Identifier: GPL-2.0
#include <linux/export.h>
#include <linux/slab.h>
#include <trace/events/block.h>

#include "block.h"

void *lunar_rust_helper_block_zalloc(size_t size, gfp_t flags, int node)
{
	return kzalloc_node(size, flags, node);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_zalloc);

void lunar_rust_helper_block_spin_init(spinlock_t *lock)
{
	spin_lock_init(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_spin_init);

bool lunar_rust_helper_block_list_empty(const struct list_head *head)
{
	return list_empty_careful(head);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_list_empty);

void lunar_rust_helper_block_list_del_init(struct list_head *entry)
{
	list_del_init(entry);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_list_del_init);

void lunar_rust_helper_block_list_add(struct list_head *entry,
				      struct list_head *head, bool first)
{
	if (first)
		list_add(entry, head);
	else
		list_add_tail(entry, head);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_list_add);

void lunar_rust_helper_block_list_move(struct list_head *entry,
				       struct list_head *after)
{
	list_move(entry, after);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_list_move);

void lunar_rust_helper_block_trace_insert(struct request *rq)
{
	trace_block_rq_insert(rq);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_trace_insert);

void lunar_rust_helper_block_warn_fifos(bool first, bool second)
{
	WARN_ON_ONCE(first);
	WARN_ON_ONCE(second);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_warn_fifos);

void lunar_rust_helper_block_warn(const char *message)
{
	WARN(1, "%s", message);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_block_warn);

/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_BLOCK_H
#define LUNAR_RUST_LUNAR_CSRC_BLOCK_H

#include <linux/blk-mq.h>
#include <linux/spinlock.h>

void *lunar_rust_helper_block_zalloc(size_t size, gfp_t flags, int node);
void lunar_rust_helper_block_spin_init(spinlock_t *lock);
bool lunar_rust_helper_block_list_empty(const struct list_head *head);
void lunar_rust_helper_block_list_del_init(struct list_head *entry);
void lunar_rust_helper_block_list_add(struct list_head *entry,
				      struct list_head *head, bool first);
void lunar_rust_helper_block_list_move(struct list_head *entry,
				       struct list_head *after);
void lunar_rust_helper_block_trace_insert(struct request *rq);
void lunar_rust_helper_block_warn_fifos(bool first, bool second);
void lunar_rust_helper_block_warn(const char *message);

#endif

/* SPDX-License-Identifier: GPL-2.0 */

#ifndef __ZRAM_DEDUP_H__
#define __ZRAM_DEDUP_H__

#include <linux/rbtree.h>
#include <linux/spinlock.h>
#include <linux/types.h>

struct zram;
struct page;

/*
 * A zsmalloc object that slots with ZRAM_DEDUP share: their handle field
 * points to this entry, which holds the object handle.
 */
struct zram_entry {
	struct rb_node rb_node;
	unsigned long handle;
	u64 key;	/* page checksum << 32 | memcg id */
	u32 refcount;	/* under the lock of the hash bucket */
	u32 len;
};

/* one bucket of the hash table, a tree sorted by key */
struct zram_hash {
	spinlock_t lock;
	struct rb_root rb_root;
};

int zram_dedup_init(struct zram *zram, size_t num_pages);
void zram_dedup_fini(struct zram *zram);
struct zram_entry *zram_dedup_find(struct zram *zram, struct page *page,
				   u64 *key);
struct zram_entry *zram_dedup_insert(struct zram *zram, unsigned long handle,
				     unsigned int len, u64 key);
void zram_dedup_put(struct zram *zram, struct zram_entry *entry);

#endif /* __ZRAM_DEDUP_H__ */

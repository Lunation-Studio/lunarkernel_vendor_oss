// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Copyright (C) 2017 Joonsoo Kim.
 *
 * zram deduplication: a page written with the content of a stored object
 * takes a reference to that object instead of being compressed again.
 *
 * Joonsoo Kim's zram dedup (posted in 2017, never merged upstream), taken
 * from the Xiaomi sm8250 4.19 kernel of kernel_xiaomi_sm8250_mod, where the
 * reference count is already read under the lock. Changed for this
 * zram: crc32 (the arm64 crc32 instructions) instead of jhash, the entries
 * in a slab cache of their own, at most ZRAM_DEDUP_MAX_CMP objects
 * decompressed per write, the object freed by the last reference, and only
 * pages of the same memcg sharing an object.
 *
 * The memcg is in the key so that a write never looks at the pages of other
 * memcgs: a hit is faster than a compression, and an app could time
 * MADV_PAGEOUT of its own pages to learn whether another app has a page it
 * guessed. shortcut: pages without a memcg (id 0) share among themselves, and
 * block device writes do not pin the memcg id (swap does, in swap_cgroup), so
 * after a memcg dies a new one with its id can share the old pages; key on the
 * cgroup id instead if zram is a block device for untrusted writers.
 */

#include <linux/crc32.h>
#include <linux/highmem.h>
#include <linux/memcontrol.h>
#include <linux/mutex.h>
#include <linux/slab.h>
#include <linux/vmalloc.h>

#include "zram_drv.h"
#include "zram_dedup.h"

/* about 128 objects per bucket when the device is full */
#define ZRAM_HASH_SHIFT		7
#define ZRAM_HASH_SIZE_MIN	(1UL << 10)
#define ZRAM_HASH_SIZE_MAX	(1UL << 31)

/*
 * Different pages with the same checksum are rare unless they are made on
 * purpose; this bounds what such pages cost a write.
 */
#define ZRAM_DEDUP_MAX_CMP	4

static struct kmem_cache *zram_entry_cache;
static DEFINE_MUTEX(zram_entry_cache_lock);

static struct zram_hash *zram_dedup_hash(struct zram *zram, u64 key)
{
	return &zram->hash[(u32)(key >> 32) % zram->hash_size];
}

/* dup_data_size is the size of the objects times their references but one */
static void zram_dedup_get_locked(struct zram *zram, struct zram_entry *entry)
{
	entry->refcount++;
	atomic64_add(entry->len, &zram->stats.dup_data_size);
}

static void zram_dedup_put_locked(struct zram *zram, struct zram_hash *hash,
				  struct zram_entry *entry)
{
	if (--entry->refcount) {
		atomic64_sub(entry->len, &zram->stats.dup_data_size);
		return;
	}

	rb_erase(&entry->rb_node, &hash->rb_root);
	zs_free(zram->mem_pool, entry->handle);
	kmem_cache_free(zram_entry_cache, entry);
	atomic64_sub(sizeof(*entry), &zram->stats.meta_data_size);
}

void zram_dedup_put(struct zram *zram, struct zram_entry *entry)
{
	struct zram_hash *hash = zram_dedup_hash(zram, entry->key);

	spin_lock(&hash->lock);
	zram_dedup_put_locked(zram, hash, entry);
	spin_unlock(&hash->lock);
}

static bool zram_dedup_match(struct zram *zram, struct zram_entry *entry,
			     const void *mem)
{
	struct zcomp *comp = zram->comps[ZRAM_PRIMARY_COMP];
	struct zcomp_strm *zstrm;
	bool match = false;
	void *src;

	if (entry->len == PAGE_SIZE) {
		src = zs_obj_read_begin(zram->mem_pool, entry->handle,
					PAGE_SIZE, NULL);
		match = !memcmp(mem, src, PAGE_SIZE);
		zs_obj_read_end(zram->mem_pool, entry->handle, PAGE_SIZE, src);
		return match;
	}

	zstrm = zcomp_stream_get(comp);
	src = zs_obj_read_begin(zram->mem_pool, entry->handle, entry->len,
				zstrm->local_copy);
	if (!zcomp_decompress(comp, zstrm, src, entry->len, zstrm->buffer))
		match = !memcmp(mem, zstrm->buffer, PAGE_SIZE);
	zs_obj_read_end(zram->mem_pool, entry->handle, entry->len, src);
	zcomp_stream_put(zstrm);
	return match;
}

static struct zram_entry *zram_dedup_get(struct zram *zram, const void *mem,
					 u64 key)
{
	struct zram_hash *hash = zram_dedup_hash(zram, key);
	struct zram_entry *entry = NULL, *tmp;
	struct rb_node *node;
	int i;

	spin_lock(&hash->lock);
	/* the left-most entry with this key */
	node = hash->rb_root.rb_node;
	while (node) {
		tmp = rb_entry(node, struct zram_entry, rb_node);
		if (key > tmp->key) {
			node = node->rb_right;
		} else {
			if (key == tmp->key)
				entry = tmp;
			node = node->rb_left;
		}
	}

	for (i = 0; entry && i < ZRAM_DEDUP_MAX_CMP; i++) {
		/* the reference keeps the entry in the tree while it is compared */
		zram_dedup_get_locked(zram, entry);
		spin_unlock(&hash->lock);

		if (zram_dedup_match(zram, entry, mem))
			return entry;

		spin_lock(&hash->lock);
		node = rb_next(&entry->rb_node);
		zram_dedup_put_locked(zram, hash, entry);
		entry = node ? rb_entry(node, struct zram_entry, rb_node) : NULL;
		if (entry && entry->key != key)
			entry = NULL;
	}
	spin_unlock(&hash->lock);
	return NULL;
}

/* a referenced entry of the memcg of the page with its content, or NULL */
struct zram_entry *zram_dedup_find(struct zram *zram, struct page *page,
				   u64 *key)
{
	struct mem_cgroup *memcg = folio_memcg(page_folio(page));
	struct zram_entry *entry;
	void *mem;

	mem = kmap_local_page(page);
	*key = (u64)crc32_le(0, mem, PAGE_SIZE) << 32 |
	       (memcg ? mem_cgroup_id(memcg) : 0);
	entry = zram_dedup_get(zram, mem, *key);
	kunmap_local(mem);
	return entry;
}

/*
 * An entry for a new object, with the reference of the slot that stores it.
 * Without memory for it, NULL: the slot then keeps the object to itself.
 */
struct zram_entry *zram_dedup_insert(struct zram *zram, unsigned long handle,
				     unsigned int len, u64 key)
{
	struct zram_hash *hash = zram_dedup_hash(zram, key);
	struct rb_node **link = &hash->rb_root.rb_node, *parent = NULL;
	struct zram_entry *entry;

	entry = kmem_cache_alloc(zram_entry_cache,
				 __GFP_KSWAPD_RECLAIM | __GFP_NOWARN);
	if (!entry)
		return NULL;

	entry->handle = handle;
	entry->key = key;
	entry->refcount = 1;
	entry->len = len;
	atomic64_add(sizeof(*entry), &zram->stats.meta_data_size);

	spin_lock(&hash->lock);
	while (*link) {
		parent = *link;
		if (key <= rb_entry(parent, struct zram_entry, rb_node)->key)
			link = &parent->rb_left;
		else
			link = &parent->rb_right;
	}
	rb_link_node(&entry->rb_node, parent, link);
	rb_insert_color(&entry->rb_node, &hash->rb_root);
	spin_unlock(&hash->lock);
	return entry;
}

int zram_dedup_init(struct zram *zram, size_t num_pages)
{
	size_t i;

	mutex_lock(&zram_entry_cache_lock);
	if (!zram_entry_cache)
		zram_entry_cache = KMEM_CACHE(zram_entry, 0);
	mutex_unlock(&zram_entry_cache_lock);
	if (!zram_entry_cache)
		return -ENOMEM;

	zram->hash_size = clamp(num_pages >> ZRAM_HASH_SHIFT,
				ZRAM_HASH_SIZE_MIN, ZRAM_HASH_SIZE_MAX);
	zram->hash = vmalloc_array(zram->hash_size, sizeof(*zram->hash));
	if (!zram->hash)
		return -ENOMEM;

	for (i = 0; i < zram->hash_size; i++) {
		spin_lock_init(&zram->hash[i].lock);
		zram->hash[i].rb_root = RB_ROOT;
	}
	return 0;
}

/* after all the slots are freed */
void zram_dedup_fini(struct zram *zram)
{
	vfree(zram->hash);
	zram->hash = NULL;
	zram->hash_size = 0;
}

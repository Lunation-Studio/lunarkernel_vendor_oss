/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * Kernel inlines and macros that the engine's kernel side calls, wrapped in
 * functions (kernel.c). Private to memcomp.
 */
#ifndef LUNAR_MM_MEMCOMP_KERNEL_H
#define LUNAR_MM_MEMCOMP_KERNEL_H

#include <linux/types.h>

struct block_device;
struct folio;
struct mem_cgroup;
struct page;
struct zram;

/* A zeroed page for a table leaf: no I/O, no retries, no warning. */
void *memcomp_leaf_alloc(void);

void memcomp_leaf_free(void *leaf);

/* A zeroed page for a spare leaf, made in process context: it may reclaim. */
void *memcomp_spare_alloc(void);

/*
 * A pool object of len bytes, or 0. Without wait it only wakes kswapd, as
 * the first try of 6.12 zram; with wait it may sleep, as the write of the
 * xring zram.
 */
unsigned long memcomp_obj_alloc(struct zram *zram, size_t len, bool wait);

void *memcomp_kmap(struct page *page);

void memcomp_kunmap(void *addr);

/*
 * The memory cgroup of a page that the host writes, or NULL. Only a user
 * memory charge is used: it keeps the cgroup, and its parents, while the
 * page is written. A kernel memory charge does not, so it gives NULL.
 */
struct mem_cgroup *memcomp_page_memcg(struct page *page);

/* NULL for the root cgroup. */
struct mem_cgroup *memcomp_memcg_parent(struct mem_cgroup *memcg);

unsigned short memcomp_memcg_id(struct mem_cgroup *memcg);

/*
 * Online and not dying. The cgroup core sets CSS_DYING before an RCU grace
 * period that ends before the offline hook runs.
 */
bool memcomp_memcg_online(struct mem_cgroup *memcg);

/* Whether the current task is in reclaim (has a reclaim state). */
bool memcomp_in_reclaim(void);

/*
 * Whether the current process is swapoff unusing its pages (or KSM
 * unmerging, which sets the same flag).
 */
bool memcomp_swapoff(void);

void memcomp_resched(void);

unsigned int memcomp_cpus(void);

/* The folio of a page, its number of pages and its page at index i. */
struct folio *memcomp_page_folio(struct page *page);
unsigned long memcomp_folio_pages(struct folio *folio);
struct page *memcomp_folio_page(struct folio *folio, unsigned long i);

void memcomp_flush_page(struct page *page);

/* The first sector of bdev on its disk (0 for a whole disk). */
sector_t memcomp_start_sect(struct block_device *bdev);

/*
 * Ends a synchronous swap read of the locked folio that a hook took over, as
 * __end_swap_bio_read() ends one of a bio: uptodate if ok, else the core's
 * alert with the device and sector (relative to bdev); then unlocked.
 */
void memcomp_read_end(struct folio *folio, bool ok, struct block_device *bdev,
		      sector_t sector);

#endif /* LUNAR_MM_MEMCOMP_KERNEL_H */

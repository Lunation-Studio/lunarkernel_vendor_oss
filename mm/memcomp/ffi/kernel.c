// SPDX-License-Identifier: GPL-2.0-only
/* The kernel inlines and macros of kernel.h, as functions for the Rust side. */

#include <linux/blkdev.h>
#include <linux/cpumask.h>
#include <linux/err.h>
#include <linux/gfp.h>
#include <linux/highmem.h>
#include <linux/memcontrol.h>
#include <linux/oom.h>
#include <linux/pagemap.h>
#include <linux/sched.h>
#include <lunar/zram.h>

#include "kernel.h"

void *memcomp_leaf_alloc(void)
{
	return (void *)__get_free_page(GFP_NOIO | __GFP_NORETRY | __GFP_NOWARN |
				       __GFP_ZERO);
}

void memcomp_leaf_free(void *leaf)
{
	free_page((unsigned long)leaf);
}

void *memcomp_spare_alloc(void)
{
	return (void *)__get_free_page(GFP_KERNEL | __GFP_NOWARN | __GFP_ZERO);
}

unsigned long memcomp_obj_alloc(struct zram *zram, size_t len, bool wait)
{
	gfp_t gfp = __GFP_HIGHMEM | __GFP_MOVABLE;
	unsigned long handle;

	/* zram_write_page()'s two attempts */
	gfp |= wait ? GFP_NOIO : __GFP_KSWAPD_RECLAIM | __GFP_NOWARN;
	handle = zram_pool_alloc(zram, len, gfp);
	return IS_ERR_VALUE(handle) ? 0 : handle;
}

void *memcomp_kmap(struct page *page)
{
	return kmap_local_page(page);
}

void memcomp_kunmap(void *addr)
{
	kunmap_local(addr);
}

struct mem_cgroup *memcomp_page_memcg(struct page *page)
{
	struct folio *folio = page_folio(page);

	/* a kernel memory charge does not keep its cgroup: count it for the root */
	if (folio_test_slab(folio) || folio_memcg_kmem(folio))
		return NULL;
	return folio_memcg(folio);
}

struct mem_cgroup *memcomp_memcg_parent(struct mem_cgroup *memcg)
{
	return parent_mem_cgroup(memcg);
}

unsigned short memcomp_memcg_id(struct mem_cgroup *memcg)
{
	return mem_cgroup_id(memcg);
}

bool memcomp_memcg_online(struct mem_cgroup *memcg)
{
	return mem_cgroup_online(memcg) && !css_is_dying(&memcg->css);
}

bool memcomp_in_reclaim(void)
{
	return current->reclaim_state;
}

bool memcomp_swapoff(void)
{
	return oom_task_origin(current);
}

void memcomp_resched(void)
{
	cond_resched();
}

unsigned int memcomp_cpus(void)
{
	return num_possible_cpus();
}

struct folio *memcomp_page_folio(struct page *page)
{
	return page_folio(page);
}

unsigned long memcomp_folio_pages(struct folio *folio)
{
	return folio_nr_pages(folio);
}

struct page *memcomp_folio_page(struct folio *folio, unsigned long i)
{
	return folio_page(folio, i);
}

void memcomp_flush_page(struct page *page)
{
	flush_dcache_page(page);
}

sector_t memcomp_start_sect(struct block_device *bdev)
{
	return get_start_sect(bdev);
}

void memcomp_read_end(struct folio *folio, bool ok, struct block_device *bdev,
		      sector_t sector)
{
	if (ok)
		folio_mark_uptodate(folio);
	else
		pr_alert_ratelimited("Read-error on swap-device (%u:%u:%llu)\n",
				     MAJOR(bdev->bd_dev), MINOR(bdev->bd_dev),
				     (unsigned long long)sector);
	folio_unlock(folio);
}

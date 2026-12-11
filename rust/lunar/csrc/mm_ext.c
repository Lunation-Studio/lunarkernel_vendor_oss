// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/blkdev.h>
#include <linux/cgroup.h>
#include <linux/errno.h>
#include <linux/eventfd.h>
#include <linux/export.h>
#include <linux/kernfs.h>
#include <linux/memcontrol.h>
#include <linux/mm.h>
#include <linux/mm_inline.h>
#include <linux/mmzone.h>
#include <linux/nodemask.h>
#include <linux/pagemap.h>
#include <linux/seq_file.h>
#include <linux/swap.h>
#include <linux/vmstat.h>

#include "mm_ext.h"

static_assert(LUNAR_LRU_BATCH == SWAP_CLUSTER_MAX);

int lunar_rust_helper_cgroup_files_add(int ssid, struct cftype *files)
{
	switch (ssid) {
	case memory_cgrp_id:
		return cgroup_add_legacy_cftypes(&memory_cgrp_subsys, files);
	case cpu_cgrp_id:
		return cgroup_add_legacy_cftypes(&cpu_cgrp_subsys, files);
	default:
		return -EINVAL;
	}
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_cgroup_files_add);

void lunar_rust_helper_cgroup_files_rm(struct cftype *files)
{
	cgroup_rm_cftypes(files);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_cgroup_files_rm);

struct mem_cgroup *
lunar_rust_helper_memcg_of_css(struct cgroup_subsys_state *css)
{
	return mem_cgroup_from_css(css);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_of_css);

struct mem_cgroup *lunar_rust_helper_memcg_root(void)
{
	return root_mem_cgroup;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_root);

bool lunar_rust_helper_memcg_tryget_online(struct mem_cgroup *memcg)
{
	return css_tryget_online(&memcg->css);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_tryget_online);

unsigned short lunar_rust_helper_memcg_id(struct mem_cgroup *memcg)
{
	return mem_cgroup_id(memcg);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_id);

bool lunar_rust_helper_memcg_dying(struct mem_cgroup *memcg)
{
	return css_is_dying(&memcg->css);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_dying);

unsigned long lunar_rust_helper_memcg_node_stat(struct mem_cgroup *memcg,
						enum node_stat_item item)
{
	return memcg_page_state(memcg, item);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_node_stat);

struct eventfd_ctx *lunar_rust_helper_eventfd_get(int fd)
{
	return eventfd_ctx_fdget(fd);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_eventfd_get);

void lunar_rust_helper_eventfd_signal(struct eventfd_ctx *ctx)
{
	eventfd_signal(ctx);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_eventfd_signal);

void lunar_rust_helper_eventfd_put(struct eventfd_ctx *ctx)
{
	eventfd_ctx_put(ctx);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_eventfd_put);

struct lruvec *lunar_rust_helper_memcg_lruvec(struct mem_cgroup *memcg,
					      struct pglist_data *pgdat)
{
	return mem_cgroup_lruvec(memcg, pgdat);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_lruvec);

bool lunar_rust_helper_lruvec_lru_gen(struct lruvec *lruvec)
{
#ifdef CONFIG_LRU_GEN
	return lruvec->lrugen.enabled;
#else
	return false;
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_lruvec_lru_gen);

unsigned long lunar_rust_helper_lruvec_file_pages(struct lruvec *lruvec)
{
	return lruvec_page_state(lruvec, NR_ACTIVE_FILE) +
	       lruvec_page_state(lruvec, NR_INACTIVE_FILE);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_lruvec_file_pages);

unsigned long lunar_rust_helper_node_file_pages(struct pglist_data *pgdat)
{
	return node_page_state_pages(pgdat, NR_ACTIVE_FILE) +
	       node_page_state_pages(pgdat, NR_INACTIVE_FILE);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_file_pages);

int lunar_rust_helper_node_id(struct pglist_data *pgdat)
{
	return pgdat->node_id;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_id);

int lunar_rust_helper_node_next_memory(int nid)
{
	nid = nid < 0 ? first_node(node_states[N_MEMORY]) :
			next_node(nid, node_states[N_MEMORY]);
	return nid < MAX_NUMNODES ? nid : -1;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_next_memory);

struct pglist_data *lunar_rust_helper_node_data(int nid)
{
	return NODE_DATA(nid);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_data);

/*
 * Takes a folio off the LRU with a reference, as isolate_lru_folios() does for
 * one folio, under the LRU lock. A folio already being isolated elsewhere
 * (PG_lru clear) or being freed stays where it is.
 */
static bool lru_isolate_folio(struct lruvec *lruvec, struct folio *folio,
			      struct lunar_lru_walk *walk)
{
	if (!folio_test_lru(folio)) {
		walk->not_lru++;
		return false;
	}

	if (unlikely(!folio_try_get(folio)))
		return false;

	if (!folio_test_clear_lru(folio)) {
		walk->raced++;
		folio_put(folio);
		return false;
	}

	lruvec_del_folio(lruvec, folio);
	return true;
}

/* Inactive file, then active file, in list order from the tail. */
static int lru_isolate_classic(struct lruvec *lruvec,
			       struct lunar_lru_walk *walk, struct folio **out)
{
	struct list_head *src;
	struct folio *folio;
	unsigned long flags;
	unsigned int batch = 0;
	int nr = 0;

	if (!walk->started) {
		walk->lru = LRU_INACTIVE_FILE;
		walk->started = true;
	}
	if (walk->scanned >= walk->max_scan || walk->lru > LRU_ACTIVE_FILE)
		return -1;

	spin_lock_irqsave(&lruvec->lru_lock, flags);
	while (walk->scanned < walk->max_scan && batch < LUNAR_LRU_BATCH) {
		src = &lruvec->lists[walk->lru];
		if (list_empty(src)) {
			if (++walk->lru > LRU_ACTIVE_FILE)
				break;
			continue;
		}

		folio = lru_to_folio(src);
		walk->scanned += folio_nr_pages(folio);
		batch++;

		if (lru_isolate_folio(lruvec, folio, walk))
			out[nr++] = folio;
		else
			list_move(&folio->lru, src);
	}
	spin_unlock_irqrestore(&lruvec->lru_lock, flags);

	return nr;
}

#ifdef CONFIG_LRU_GEN
/*
 * The file generations from the oldest to the youngest, each from the highest
 * zone down. The oldest generations may be evicted while the lock is dropped:
 * a batch that finds the walk behind min_seq restarts at min_seq.
 */
static int lru_isolate_gen(struct lruvec *lruvec, struct lunar_lru_walk *walk,
			   struct folio **out)
{
	struct lru_gen_folio *lrugen = &lruvec->lrugen;
	struct list_head *src;
	struct folio *folio;
	unsigned long flags;
	unsigned int batch = 0;
	int nr = 0;

	if (!walk->started) {
		walk->seq = 0;
		walk->zone = MAX_NR_ZONES - 1;
		walk->started = true;
	}
	if (walk->done)
		return -1;

	spin_lock_irqsave(&lruvec->lru_lock, flags);
	if (walk->seq < lrugen->min_seq[LRU_GEN_FILE]) {
		walk->seq = lrugen->min_seq[LRU_GEN_FILE];
		walk->zone = MAX_NR_ZONES - 1;
	}
	while (batch < LUNAR_LRU_BATCH) {
		if (walk->scanned >= walk->max_scan ||
		    walk->seq > lrugen->max_seq) {
			walk->done = true;
			break;
		}

		src = &lrugen->folios[walk->seq % MAX_NR_GENS][LRU_GEN_FILE]
				     [walk->zone];
		if (list_empty(src)) {
			if (--walk->zone < 0) {
				walk->zone = MAX_NR_ZONES - 1;
				walk->seq++;
			}
			continue;
		}

		folio = lru_to_folio(src);
		walk->scanned += folio_nr_pages(folio);
		batch++;

		if (lru_isolate_folio(lruvec, folio, walk))
			out[nr++] = folio;
		else
			list_move(&folio->lru, src);
	}
	spin_unlock_irqrestore(&lruvec->lru_lock, flags);

	return nr;
}
#endif

int lunar_rust_helper_lru_isolate_file(struct lruvec *lruvec,
				       struct lunar_lru_walk *walk,
				       struct folio **out)
{
#ifdef CONFIG_LRU_GEN
	if (walk->mglru)
		return lru_isolate_gen(lruvec, walk, out);
#endif
	return lru_isolate_classic(lruvec, walk, out);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_lru_isolate_file);

void lunar_rust_helper_folio_putback_lru(struct folio *folio)
{
	folio_add_lru(folio);
	folio_put(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_putback_lru);

bool lunar_rust_helper_folio_trylock(struct folio *folio)
{
	return folio_trylock(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_trylock);

bool lunar_rust_helper_folio_hugetlb(struct folio *folio)
{
	return folio_test_hugetlb(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_hugetlb);

u32 lunar_rust_helper_bdev_dev(struct block_device *bdev)
{
	return bdev->bd_dev;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bdev_dev);

bool lunar_rust_helper_lru_gen_on(void)
{
	return lru_gen_enabled();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_lru_gen_on);

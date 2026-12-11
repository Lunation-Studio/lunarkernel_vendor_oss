/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_MM_EXT_H
#define LUNAR_RUST_LUNAR_CSRC_MM_EXT_H

#include <linux/mmzone.h>
#include <linux/types.h>

struct block_device;
struct cftype;
struct cgroup_subsys_state;
struct eventfd_ctx;
struct folio;
struct lruvec;
struct mem_cgroup;
struct page;
struct pglist_data;

/*
 * cgroup v1 files of the memory (memory_cgrp_id) or cpu (cpu_cgrp_id)
 * controller; -EINVAL for another controller. Like the rest of this file, it
 * needs CONFIG_MEMCG, and CONFIG_CGROUP_SCHED for the cpu controller. Process
 * context. The array ends with a zeroed entry and stays at its address while
 * added: the cgroup core writes into its entries.
 */
int lunar_rust_helper_cgroup_files_add(int ssid, struct cftype *files);
void lunar_rust_helper_cgroup_files_rm(struct cftype *files);
/* The memcg of a css of the memory controller. */
struct mem_cgroup *
lunar_rust_helper_memcg_of_css(struct cgroup_subsys_state *css);

/* The root memcg, never freed; NULL when the memory controller is disabled. */
struct mem_cgroup *lunar_rust_helper_memcg_root(void);
/* Any context with a live memcg (a reference or RCU): css_tryget_online(). */
bool lunar_rust_helper_memcg_tryget_online(struct mem_cgroup *memcg);
/* Any context with a live memcg (a reference): mem_cgroup_id(). */
unsigned short lunar_rust_helper_memcg_id(struct mem_cgroup *memcg);
/* Any context with a live memcg (a reference): css_is_dying(&memcg->css). */
bool lunar_rust_helper_memcg_dying(struct mem_cgroup *memcg);
/* Any context with a live memcg (a reference): memcg_page_state(), clamped at 0. */
unsigned long lunar_rust_helper_memcg_node_stat(struct mem_cgroup *memcg,
						enum node_stat_item item);

/* eventfd: get in process context; signal in any context; put drops the reference. */
struct eventfd_ctx *lunar_rust_helper_eventfd_get(int fd);
void lunar_rust_helper_eventfd_signal(struct eventfd_ctx *ctx);
void lunar_rust_helper_eventfd_put(struct eventfd_ctx *ctx);

/* A live node and memcg (a reference): the memcg's lruvec on the node. */
struct lruvec *lunar_rust_helper_memcg_lruvec(struct mem_cgroup *memcg,
					      struct pglist_data *pgdat);
/* Whether the lruvec keeps its pages on the multi-gen LRU (lrugen.enabled). */
bool lunar_rust_helper_lruvec_lru_gen(struct lruvec *lruvec);
/* NR_ACTIVE_FILE + NR_INACTIVE_FILE of the lruvec, and of the whole node. */
unsigned long lunar_rust_helper_lruvec_file_pages(struct lruvec *lruvec);
unsigned long lunar_rust_helper_node_file_pages(struct pglist_data *pgdat);
/* lru_gen_enabled(): the multi-gen LRU static key; false without CONFIG_LRU_GEN. */
bool lunar_rust_helper_lru_gen_on(void);
int lunar_rust_helper_node_id(struct pglist_data *pgdat);
/*
 * The first node with memory after nid (-1 starts the walk), or -1 after the
 * last one; and the node's data, which is never freed.
 */
int lunar_rust_helper_node_next_memory(int nid);
struct pglist_data *lunar_rust_helper_node_data(int nid);

/* The most folios that one isolation batch takes (SWAP_CLUSTER_MAX). */
#define LUNAR_LRU_BATCH 32

/*
 * Where a walk over the file LRU of one lruvec stands. Zero it, then set mglru
 * and max_scan; only the helper below changes it afterwards.
 */
struct lunar_lru_walk {
	unsigned long max_scan;
	unsigned long scanned;
	unsigned long not_lru;
	unsigned long raced;
	unsigned long seq;
	int lru;
	int zone;
	bool mglru;
	bool started;
	bool done;
};

/*
 * One batch of the walk: takes the LRU lock with interrupts off, isolates up to
 * LUNAR_LRU_BATCH file folios into out[] (each with a reference, off the LRU),
 * drops the lock and returns how many. Returns -1 once the walk is over, without
 * taking the lock. Any context that may take the LRU lock; the memcg and node
 * stay live.
 */
int lunar_rust_helper_lru_isolate_file(struct lruvec *lruvec,
				       struct lunar_lru_walk *walk,
				       struct folio **out);
/* An isolated folio back on the LRU, and its isolation reference dropped. */
void lunar_rust_helper_folio_putback_lru(struct folio *folio);
bool lunar_rust_helper_folio_trylock(struct folio *folio);
bool lunar_rust_helper_folio_hugetlb(struct folio *folio);

/* The device number of a live block device. */
u32 lunar_rust_helper_bdev_dev(struct block_device *bdev);

#endif

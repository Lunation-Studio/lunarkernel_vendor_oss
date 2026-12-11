/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_CACHE_V6_12_H
#define LUNAR_RUST_LUNAR_CSRC_CACHE_V6_12_H

#include <linux/types.h>

struct address_space;
struct file;
struct folio;
struct inode;
struct mem_cgroup;

/* Whether the memory controller is off (cgroup_disable=memory). */
bool lunar_rust_helper_memcg_disabled(void);

/*
 * The OEM page flags PG_oem_reserved_1 + @nr (@nr 0 to 3) of a referenced
 * folio, with atomic bit operations, as PAGEFLAG(.., PF_HEAD) accessors do.
 */
bool lunar_rust_helper_folio_test_oem(struct folio *folio, unsigned int nr);
void lunar_rust_helper_folio_set_oem(struct folio *folio, unsigned int nr);
void lunar_rust_helper_folio_clear_oem(struct folio *folio, unsigned int nr);

/* folio->private of a referenced folio. */
void *lunar_rust_helper_folio_private(struct folio *folio);
void lunar_rust_helper_folio_set_private(struct folio *folio, void *private);

/*
 * Whether a referenced folio is charged to @memcg now: folio_memcg(folio) ==
 * memcg. Compares the pointers only.
 */
bool lunar_rust_helper_folio_charged_to(struct folio *folio,
					struct mem_cgroup *memcg);

/*
 * folio_isolate_lru(): takes a referenced folio off its LRU with a reference
 * of its own; false when it is not on an LRU or someone else is taking it off.
 * Task context with interrupts on (false and a warning otherwise).
 */
bool lunar_rust_helper_folio_isolate(struct folio *folio);
void lunar_rust_helper_folio_put(struct folio *folio);

/* mapping->host, and mapping_empty(). */
struct inode *lunar_rust_helper_mapping_host(struct address_space *mapping);
bool lunar_rust_helper_mapping_empty(struct address_space *mapping);

/* The most entries that one batch of a page cache walk looks at (PAGEVEC_SIZE). */
#define LUNAR_CACHE_BATCH 31

/*
 * Where a walk over the page cache of one mapping stands: set index (the first
 * page index) and end (the last one); only the helper below changes it.
 */
struct lunar_cache_walk {
	unsigned long index;
	unsigned long end;
	bool done;
};

/*
 * One batch of the walk: looks at up to LUNAR_CACHE_BATCH entries from
 * walk->index under RCU, as find_get_entries() does, and puts the folios among
 * them into out[], each with a reference; shadow, swap and DAX entries count
 * but are left out. walk->index moves past the whole last entry (all pages of
 * a large folio), so each folio comes once. Returns how many folios, or -1 once
 * no entry is left.
 */
int lunar_rust_helper_cache_find(struct address_space *mapping,
				 struct lunar_cache_walk *walk,
				 struct folio **out);

/*
 * The four bits of inode->i_state from bit LUNAR_INODE_OEM_SHIFT up, which no
 * kernel flag uses: read without i_lock, and changed under it (the bits in
 * @clear cleared, then the bits in @set set).
 */
#define LUNAR_INODE_OEM_SHIFT 28
unsigned int lunar_rust_helper_inode_oem(struct inode *inode);
void lunar_rust_helper_inode_set_oem(struct inode *inode, unsigned int clear,
				     unsigned int set);
struct address_space *lunar_rust_helper_inode_mapping(struct inode *inode);

/*
 * The inode whose page cache a regular file opened for I/O reads: an overlayfs
 * file leads to the file that overlayfs opened underneath (its private_data),
 * through every layer. NULL for an O_PATH file or one that is not regular.
 */
struct inode *lunar_rust_helper_file_cache_inode(struct file *file);

#endif

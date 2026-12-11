// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <linux/file.h>
#include <linux/fs.h>
#include <linux/memcontrol.h>
#include <linux/mm.h>
#include <linux/mm_inline.h>
#include <linux/page-flags.h>
#include <linux/pagemap.h>
#include <linux/pagevec.h>
#include <linux/rcupdate.h>
#include <linux/spinlock.h>
#include <linux/swap.h>
#include <linux/xarray.h>

#include <uapi/linux/magic.h>

#include "cache_v6_12.h"

static_assert(LUNAR_CACHE_BATCH == PAGEVEC_SIZE);
/* The OEM bits sit above every inode state flag of this branch. */
static_assert(!((I_NEW | I_SYNC | I_LRU_ISOLATING | I_DIRTY_ALL | I_WILL_FREE |
		 I_FREEING | I_CLEAR | I_REFERENCED | I_LINKABLE | I_WB_SWITCH |
		 I_OVL_INUSE | I_CREATING | I_DONTCACHE | I_SYNC_QUEUED |
		 I_PINNING_NETFS_WB) >>
		LUNAR_INODE_OEM_SHIFT));

bool lunar_rust_helper_memcg_disabled(void)
{
	return mem_cgroup_disabled();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_disabled);

static unsigned long *folio_oem_word(struct folio *folio)
{
	return &folio->flags;
}

bool lunar_rust_helper_folio_test_oem(struct folio *folio, unsigned int nr)
{
	return test_bit(PG_oem_reserved_1 + nr, folio_oem_word(folio));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_test_oem);

void lunar_rust_helper_folio_set_oem(struct folio *folio, unsigned int nr)
{
	set_bit(PG_oem_reserved_1 + nr, folio_oem_word(folio));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_set_oem);

void lunar_rust_helper_folio_clear_oem(struct folio *folio, unsigned int nr)
{
	clear_bit(PG_oem_reserved_1 + nr, folio_oem_word(folio));
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_clear_oem);

void *lunar_rust_helper_folio_private(struct folio *folio)
{
	return folio->private;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_private);

void lunar_rust_helper_folio_set_private(struct folio *folio, void *private)
{
	folio->private = private;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_set_private);

bool lunar_rust_helper_folio_charged_to(struct folio *folio,
					struct mem_cgroup *memcg)
{
	bool same;

	/* folio_memcg() of a kmem folio reads its objcg under RCU. */
	rcu_read_lock();
	same = folio_memcg(folio) == memcg;
	rcu_read_unlock();
	return same;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_charged_to);

/*
 * folio_isolate_lru(), which mm/internal.h keeps from the public headers. The caller holds a
 * reference, so the zero-count check of the original stays out.
 */
bool lunar_rust_helper_folio_isolate(struct folio *folio)
{
	struct lruvec *lruvec;

	/* The unlock below turns interrupts on. */
	if (WARN_ON_ONCE(irqs_disabled()))
		return false;

	if (!folio_test_clear_lru(folio))
		return false;

	folio_get(folio);
	lruvec = folio_lruvec_lock_irq(folio);
	lruvec_del_folio(lruvec, folio);
	unlock_page_lruvec_irq(lruvec);
	return true;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_isolate);

void lunar_rust_helper_folio_put(struct folio *folio)
{
	folio_put(folio);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_put);

struct inode *lunar_rust_helper_mapping_host(struct address_space *mapping)
{
	return mapping->host;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_mapping_host);

bool lunar_rust_helper_mapping_empty(struct address_space *mapping)
{
	return mapping_empty(mapping);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_mapping_empty);

/*
 * The next entry at or after the walk's index and at most max, with a
 * reference if it is a folio (find_get_entry() of mm/filemap.c).
 */
static struct folio *cache_find_entry(struct xa_state *xas, pgoff_t max)
{
	struct folio *folio;

retry:
	folio = xas_find(xas, max);
	if (xas_retry(xas, folio))
		goto retry;
	/*
	 * A shadow entry of a recently evicted page, a swap entry from
	 * shmem/tmpfs or a DAX entry: returned without a reference.
	 */
	if (!folio || xa_is_value(folio))
		return folio;

	if (!folio_try_get(folio))
		goto reset;

	if (unlikely(folio != xas_reload(xas))) {
		folio_put(folio);
		goto reset;
	}

	return folio;
reset:
	xas_reset(xas);
	goto retry;
}

int lunar_rust_helper_cache_find(struct address_space *mapping,
				 struct lunar_cache_walk *walk,
				 struct folio **out)
{
	XA_STATE(xas, &mapping->i_pages, walk->index);
	struct folio *folio, *last_entry = NULL;
	unsigned long last = walk->index, pages = 1, next;
	unsigned int entries = 0;
	int nr = 0;

	if (walk->done)
		return -1;

	rcu_read_lock();
	while ((folio = cache_find_entry(&xas, walk->end)) != NULL) {
		last = xas.xa_index;
		last_entry = folio;
		if (!xa_is_value(folio))
			out[nr++] = folio;
		if (++entries == LUNAR_CACHE_BATCH)
			break;
	}
	/* Continue after the whole last entry, as find_get_entries() does. */
	if (last_entry) {
		if (xa_is_value(last_entry))
			pages = 1UL << xa_get_order(&mapping->i_pages, last);
		else
			pages = folio_nr_pages(last_entry);
	}
	rcu_read_unlock();

	if (!entries) {
		walk->done = true;
		return -1;
	}
	next = round_down(last + pages, pages);
	if (next <= last)
		walk->done = true;
	else
		walk->index = next;
	return nr;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_cache_find);

unsigned int lunar_rust_helper_inode_oem(struct inode *inode)
{
	return READ_ONCE(inode->i_state) >> LUNAR_INODE_OEM_SHIFT;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_inode_oem);

void lunar_rust_helper_inode_set_oem(struct inode *inode, unsigned int clear,
				     unsigned int set)
{
	spin_lock(&inode->i_lock);
	inode->i_state &= ~((clear & 0xf) << LUNAR_INODE_OEM_SHIFT);
	inode->i_state |= (set & 0xf) << LUNAR_INODE_OEM_SHIFT;
	spin_unlock(&inode->i_lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_inode_set_oem);

struct address_space *lunar_rust_helper_inode_mapping(struct inode *inode)
{
	return inode->i_mapping;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_inode_mapping);

struct inode *lunar_rust_helper_file_cache_inode(struct file *file)
{
	struct inode *inode = file_inode(file);

	/* Only an opened overlayfs regular file has the real file in private_data. */
	if ((file->f_mode & FMODE_PATH) || !S_ISREG(inode->i_mode))
		return NULL;

	while (inode->i_sb->s_magic == OVERLAYFS_SUPER_MAGIC) {
		file = file->private_data;
		inode = file_inode(file);
	}

	return inode;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_file_cache_inode);

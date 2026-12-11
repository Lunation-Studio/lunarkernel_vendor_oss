// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <linux/errno.h>
#include <linux/irqflags.h>
#include <linux/memcontrol.h>
#include <linux/mm.h>
#include <linux/rcupdate.h>

#include "mm_v6_12.h"

void lunar_rust_helper_memcg_move_begin(struct mem_cgroup *memcg)
{
	atomic_inc(&memcg->moving_account);
	synchronize_rcu();
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_move_begin);

void lunar_rust_helper_memcg_move_end(struct mem_cgroup *memcg)
{
	atomic_dec(&memcg->moving_account);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_memcg_move_end);

int lunar_rust_helper_folio_move_charge_to_root(struct folio *folio,
						struct mem_cgroup *from)
{
	/* compound only picks folio_nr_pages() over 1: the same count for a small folio. */
	unsigned int nr_pages = folio_nr_pages(folio);
	int ret;

	if (irqs_disabled() || mem_cgroup_is_root(from))
		return -EINVAL;
	/*
	 * A file folio that truncation took out of the page cache has had its
	 * statistics taken off already, and a PMD-sized one would leave its THP
	 * counter behind: the move would charge root twice for the first and
	 * never for the second.
	 */
	if (!folio_test_anon(folio) &&
	    ((!folio->mapping && !folio_test_swapcache(folio)) ||
	     folio_test_pmd_mappable(folio)))
		return -EINVAL;
	ret = mem_cgroup_move_account(folio, folio_test_large(folio), from,
				      root_mem_cgroup);
	/*
	 * mem_cgroup_move_account() moves the memcg and its statistics, not the
	 * page counters: uncharge @from as the v1 charge mover does after its
	 * moves. The root takes no charge, so nothing is charged in its place.
	 */
	if (!ret)
		mem_cgroup_cancel_charge(from, nr_pages);
	return ret;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_folio_move_charge_to_root);

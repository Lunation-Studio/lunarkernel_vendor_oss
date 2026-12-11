/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_MM_V6_12_H
#define LUNAR_RUST_LUNAR_CSRC_MM_V6_12_H

struct folio;
struct mem_cgroup;

/*
 * Marks @memcg as moving charges, so folio_memcg_lock() takes its move_lock,
 * and waits for the RCU-only updaters that started before (the v1 charge
 * mover's protocol). Sleeps. Pair with lunar_rust_helper_memcg_move_end().
 */
void lunar_rust_helper_memcg_move_begin(struct mem_cgroup *memcg);
void lunar_rust_helper_memcg_move_end(struct mem_cgroup *memcg);

/*
 * An isolated, locked folio: moves its charge from @from to the root memcg and
 * uncharges @from and its parents, which the root never charges. @from must be
 * between lunar_rust_helper_memcg_move_begin() and _end(). -EINVAL when the
 * folio is not charged to @from, @from is the root, or interrupts are off
 * (mem_cgroup_move_account() turns them on). android17-6.18 no longer moves
 * charges.
 */
int lunar_rust_helper_folio_move_charge_to_root(struct folio *folio,
						struct mem_cgroup *from);

#endif

/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Helpers of lunar::sync::BitLockClass, built on both branches. A separate
 * translation unit, so that the DWARF and CRCs of the other helper exports
 * stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix.
 *
 * The lock is bit @bit of the word at @word (linux/bit_spinlock.h). The
 * lockdep map stands for every lock of one class; without CONFIG_LOCKDEP the
 * map has no fields and the helpers do not touch it.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_BIT_LOCK_H
#define LUNAR_RUST_LUNAR_CSRC_BIT_LOCK_H

struct lock_class_key;
struct lockdep_map;

/* linux/lockdep.h: lockdep_init_map_wait() of a spinning lock (LD_WAIT_SPIN). */
void lunar_rust_helper_bit_lock_init(struct lockdep_map *map, const char *name,
				     struct lock_class_key *key);
/* lock_map_acquire(map) at the caller's address, then bit_spin_lock(bit, word). */
void lunar_rust_helper_bit_lock(unsigned long *word, unsigned int bit,
				struct lockdep_map *map);
/* lock_map_release(map) at the caller's address, then bit_spin_unlock(bit, word). */
void lunar_rust_helper_bit_unlock(unsigned long *word, unsigned int bit,
				  struct lockdep_map *map);

#endif

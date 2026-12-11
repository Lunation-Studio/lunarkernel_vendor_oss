// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

/* bit_spinlock.h uses cpu_relax() without including its header. */
#include <linux/processor.h>

#include <linux/bit_spinlock.h>
#include <linux/export.h>
#include <linux/lockdep.h>

#include "bit_lock.h"

void lunar_rust_helper_bit_lock_init(struct lockdep_map *map, const char *name,
				     struct lock_class_key *key)
{
	lockdep_init_map_wait(map, name, key, 0, LD_WAIT_SPIN);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bit_lock_init);

void lunar_rust_helper_bit_lock(unsigned long *word, unsigned int bit,
				struct lockdep_map *map)
{
	lock_acquire_exclusive(map, 0, 0, NULL, _RET_IP_);
	/* BitLockClass::new() keeps @bit inside the word: no word offset. */
	bit_spin_lock(bit % BITS_PER_LONG, word);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bit_lock);

void lunar_rust_helper_bit_unlock(unsigned long *word, unsigned int bit,
				  struct lockdep_map *map)
{
	lock_release(map, _RET_IP_);
	bit_spin_unlock(bit % BITS_PER_LONG, word);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_bit_unlock);

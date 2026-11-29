// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <linux/lockdep.h>
#include <linux/spinlock.h>

#include "sync.h"

void lunar_rust_helper_static_spin_init(struct spinlock *lock, const char *name,
					struct lock_class_key *key)
{
#if defined(CONFIG_PREEMPT_RT)
	__spin_lock_init(lock, name, key, false);
#elif defined(CONFIG_DEBUG_SPINLOCK)
	__raw_spin_lock_init(spinlock_check(lock), name, key, LD_WAIT_CONFIG);
#else
	spin_lock_init(lock);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_init);

void lunar_rust_helper_static_spin_lock(struct spinlock *lock)
{
	spin_lock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_lock);

void lunar_rust_helper_static_spin_unlock(struct spinlock *lock)
{
	spin_unlock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_unlock);

void lunar_rust_helper_static_spin_lock_bh(struct spinlock *lock)
{
	spin_lock_bh(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_lock_bh);

void lunar_rust_helper_static_spin_unlock_bh(struct spinlock *lock)
{
	spin_unlock_bh(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_unlock_bh);

unsigned long lunar_rust_helper_static_spin_lock_irqsave(struct spinlock *lock)
{
	unsigned long flags;

	spin_lock_irqsave(lock, flags);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_lock_irqsave);

void lunar_rust_helper_static_spin_unlock_irqrestore(struct spinlock *lock,
						     unsigned long flags)
{
	spin_unlock_irqrestore(lock, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_static_spin_unlock_irqrestore);

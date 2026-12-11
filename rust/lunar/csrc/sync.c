// SPDX-License-Identifier: GPL-2.0
/* Separate translation unit: do not alter the DWARF of existing helper exports. */

#include <linux/export.h>
#include <linux/lockdep.h>
#include <linux/mutex.h>
#include <linux/spinlock.h>
#include <linux/timer.h>
#include <linux/version.h>
#include <linux/workqueue.h>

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

void lunar_rust_helper_c_owned_raw_spin_init(raw_spinlock_t *lock,
					     const char *name,
					     struct lock_class_key *key)
{
#ifdef CONFIG_DEBUG_SPINLOCK
	__raw_spin_lock_init(lock, name, key, LD_WAIT_SPIN);
#else
	raw_spin_lock_init(lock);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_init);

unsigned long
lunar_rust_helper_c_owned_raw_spin_lock_irqsave(raw_spinlock_t *lock)
{
	unsigned long flags;

	raw_spin_lock_irqsave(lock, flags);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_lock_irqsave);

void lunar_rust_helper_c_owned_raw_spin_unlock_irqrestore(raw_spinlock_t *lock,
							  unsigned long flags)
{
	raw_spin_unlock_irqrestore(lock, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_unlock_irqrestore);

void lunar_rust_helper_c_owned_raw_spin_lock(raw_spinlock_t *lock)
{
	raw_spin_lock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_lock);

void lunar_rust_helper_c_owned_raw_spin_unlock(raw_spinlock_t *lock)
{
	raw_spin_unlock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_unlock);

bool lunar_rust_helper_c_owned_raw_spin_trylock(raw_spinlock_t *lock)
{
	return raw_spin_trylock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_trylock);

void lunar_rust_helper_c_owned_raw_spin_lock_irq(raw_spinlock_t *lock)
{
	raw_spin_lock_irq(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_lock_irq);

void lunar_rust_helper_c_owned_raw_spin_unlock_irq(raw_spinlock_t *lock)
{
	raw_spin_unlock_irq(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_raw_spin_unlock_irq);

void lunar_rust_helper_c_owned_rwlock_init(rwlock_t *lock, const char *name,
					   struct lock_class_key *key)
{
#if defined(CONFIG_PREEMPT_RT) && defined(CONFIG_DEBUG_LOCK_ALLOC)
	init_rwbase_rt(&lock->rwbase);
	__rt_rwlock_init(lock, name, key);
#elif defined(CONFIG_DEBUG_SPINLOCK) && !defined(CONFIG_PREEMPT_RT)
	__rwlock_init(lock, name, key);
#else
	rwlock_init(lock);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_rwlock_init);

void lunar_rust_helper_c_owned_read_lock(rwlock_t *lock)
{
	read_lock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_read_lock);

void lunar_rust_helper_c_owned_read_unlock(rwlock_t *lock)
{
	read_unlock(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_read_unlock);

unsigned long lunar_rust_helper_c_owned_read_lock_irqsave(rwlock_t *lock)
{
	unsigned long flags;

	read_lock_irqsave(lock, flags);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_read_lock_irqsave);

void lunar_rust_helper_c_owned_read_unlock_irqrestore(rwlock_t *lock,
						      unsigned long flags)
{
	read_unlock_irqrestore(lock, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_read_unlock_irqrestore);

unsigned long lunar_rust_helper_c_owned_write_lock_irqsave(rwlock_t *lock)
{
	unsigned long flags;

	write_lock_irqsave(lock, flags);
	return flags;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_write_lock_irqsave);

void lunar_rust_helper_c_owned_write_unlock_irqrestore(rwlock_t *lock,
						       unsigned long flags)
{
	write_unlock_irqrestore(lock, flags);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_write_unlock_irqrestore);

void lunar_rust_helper_c_owned_mutex_init(struct mutex *lock, const char *name,
					  struct lock_class_key *key)
{
	__mutex_init(lock, name, key);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_mutex_init);

void lunar_rust_helper_c_owned_mutex_destroy(struct mutex *lock)
{
	mutex_destroy(lock);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_mutex_destroy);

void lunar_rust_helper_c_owned_delayed_init(struct delayed_work *work,
					    work_func_t run,
					    void (*timer)(struct timer_list *),
					    const char *name,
					    struct lock_class_key *work_key,
					    struct lock_class_key *timer_key)
{
	/*
	 * INIT_DELAYED_WORK() with the caller's keys in place of the two static
	 * keys that INIT_WORK() and __init_timer() would make up here, so that
	 * every caller keeps lockdep classes of its own. Rust passes
	 * delayed_work_timer_fn as timer.
	 */
	__INIT_WORK_KEY(&work->work, run, 0, work_key);
#ifdef CONFIG_LOCKDEP
	/* __INIT_WORK_KEY() names the map after its own argument. */
	lockdep_init_map(&work->work.lockdep_map, name, work_key, 0);
#endif
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 16, 0)
	init_timer_key(&work->timer, timer, TIMER_IRQSAFE, name, timer_key);
#else
	timer_init_key(&work->timer, timer, TIMER_IRQSAFE, name, timer_key);
#endif
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_delayed_init);

bool lunar_rust_helper_c_owned_schedule_delayed_work(struct delayed_work *work,
						     unsigned long delay)
{
	return schedule_delayed_work(work, delay);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_c_owned_schedule_delayed_work);

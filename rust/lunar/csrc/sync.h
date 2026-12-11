/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Lock helpers of lunar::sync::StaticSpin and lunar::c_owned, built on both
 * branches. A separate translation unit, so that the DWARF and CRCs of the
 * other helper exports stay as they are. Every function is exported GPL-only
 * as lunar_rust_helper_<name>; bindgen strips the prefix.
 *
 * The lock is an ordinary kernel lock at a permanent address. Init runs once,
 * before any other CPU can take the lock; every unlock pairs with the lock
 * call of the same mode on the same CPU. Each helper runs exactly the kernel
 * primitive that its comment names.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_SYNC_H
#define LUNAR_RUST_LUNAR_CSRC_SYNC_H

#include <linux/spinlock_types.h>
#include <linux/types.h>
#include <linux/workqueue.h>

struct lock_class_key;
struct mutex;
struct spinlock;

/* linux/spinlock.h: spin_lock_init() with a caller-provided name and key. */
void lunar_rust_helper_static_spin_init(struct spinlock *lock, const char *name,
					struct lock_class_key *key);
/* linux/spinlock.h: spin_lock() and spin_unlock(). */
void lunar_rust_helper_static_spin_lock(struct spinlock *lock);
void lunar_rust_helper_static_spin_unlock(struct spinlock *lock);
/* linux/spinlock.h: spin_lock_bh() and spin_unlock_bh(). */
void lunar_rust_helper_static_spin_lock_bh(struct spinlock *lock);
void lunar_rust_helper_static_spin_unlock_bh(struct spinlock *lock);
/* linux/spinlock.h: spin_lock_irqsave() and spin_unlock_irqrestore(). */
unsigned long lunar_rust_helper_static_spin_lock_irqsave(struct spinlock *lock);
void lunar_rust_helper_static_spin_unlock_irqrestore(struct spinlock *lock,
						     unsigned long flags);

/* linux/spinlock.h: raw_spin_lock_init() with a caller-provided name and key. */
void lunar_rust_helper_c_owned_raw_spin_init(raw_spinlock_t *lock,
					     const char *name,
					     struct lock_class_key *key);
/* linux/spinlock.h: raw_spin_lock_irqsave() and raw_spin_unlock_irqrestore(). */
unsigned long
lunar_rust_helper_c_owned_raw_spin_lock_irqsave(raw_spinlock_t *lock);
void lunar_rust_helper_c_owned_raw_spin_unlock_irqrestore(raw_spinlock_t *lock,
							  unsigned long flags);

/* linux/spinlock.h: raw_spin_lock() and raw_spin_unlock(). */
void lunar_rust_helper_c_owned_raw_spin_lock(raw_spinlock_t *lock);
void lunar_rust_helper_c_owned_raw_spin_unlock(raw_spinlock_t *lock);
/* linux/spinlock.h: raw_spin_trylock(). */
bool lunar_rust_helper_c_owned_raw_spin_trylock(raw_spinlock_t *lock);
/* linux/spinlock.h: raw_spin_lock_irq() and raw_spin_unlock_irq(). */
void lunar_rust_helper_c_owned_raw_spin_lock_irq(raw_spinlock_t *lock);
void lunar_rust_helper_c_owned_raw_spin_unlock_irq(raw_spinlock_t *lock);

/* linux/rwlock.h: rwlock_init() with a caller-provided name and key. */
void lunar_rust_helper_c_owned_rwlock_init(rwlock_t *lock, const char *name,
					   struct lock_class_key *key);
/* linux/rwlock.h: read_lock() and read_unlock(). */
void lunar_rust_helper_c_owned_read_lock(rwlock_t *lock);
void lunar_rust_helper_c_owned_read_unlock(rwlock_t *lock);
/* linux/rwlock.h: read_lock_irqsave() and read_unlock_irqrestore(). */
unsigned long lunar_rust_helper_c_owned_read_lock_irqsave(rwlock_t *lock);
void lunar_rust_helper_c_owned_read_unlock_irqrestore(rwlock_t *lock,
						      unsigned long flags);
/* linux/rwlock.h: write_lock_irqsave() and write_unlock_irqrestore(). */
unsigned long lunar_rust_helper_c_owned_write_lock_irqsave(rwlock_t *lock);
void lunar_rust_helper_c_owned_write_unlock_irqrestore(rwlock_t *lock,
						       unsigned long flags);

/* linux/mutex.h: mutex_init() with a caller-provided name and key. */
void lunar_rust_helper_c_owned_mutex_init(struct mutex *lock, const char *name,
					  struct lock_class_key *key);
/* linux/mutex.h: mutex_destroy(). */
void lunar_rust_helper_c_owned_mutex_destroy(struct mutex *lock);

/*
 * linux/workqueue.h: INIT_DELAYED_WORK() with a caller-provided name and the
 * keys of the work and of its timer.
 */
void lunar_rust_helper_c_owned_delayed_init(struct delayed_work *work,
					    work_func_t run,
					    void (*timer)(struct timer_list *),
					    const char *name,
					    struct lock_class_key *work_key,
					    struct lock_class_key *timer_key);
/* linux/workqueue.h: schedule_delayed_work(). */
bool lunar_rust_helper_c_owned_schedule_delayed_work(struct delayed_work *work,
						     unsigned long delay);

#endif

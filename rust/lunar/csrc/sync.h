/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Lock helpers of lunar::sync::StaticSpin, built on both branches. A separate
 * translation unit, so that the DWARF and CRCs of the other helper exports
 * stay as they are. Every function is exported GPL-only as
 * lunar_rust_helper_<name>; bindgen strips the prefix.
 *
 * The lock is an ordinary spinlock_t at a permanent address. Init runs once,
 * before any other CPU can take the lock; every unlock pairs with the lock
 * call of the same mode on the same CPU.
 */
#ifndef LUNAR_SYNC_H
#define LUNAR_SYNC_H

struct lock_class_key;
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

#endif

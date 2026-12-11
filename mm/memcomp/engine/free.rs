// SPDX-License-Identifier: GPL-2.0-only

//! Freeing slots.
//!
//! The swap core's free notification runs under a spinlock (`si->lock` on 6.12, the cluster
//! lock on 6.18) and returns before the slot can be allocated again. It never waits for a slot
//! lock: it marks the slot and, if the lock is held, the holder frees the entry when it
//! unlocks. A free is never lost, so nothing is left for an overwrite to free later.

use super::meta::Entry;
use super::stats::inc;
use super::{
    Engine,
    Env, //
};

impl<E: Env> Engine<E> {
    /// Frees slot `index` for the swap core; does not wait and does not sleep.
    pub(crate) fn free(&self, index: usize) {
        let Some(slot) = self.slots.get(index) else {
            return;
        };
        if slot.mark_free() {
            inc(&self.stats.free_delegated);
            return;
        }
        // Unlocking does the free; a path that took the lock in between does it instead.
        match self.try_lock(slot) {
            Some(lock) => drop(lock),
            None => inc(&self.stats.free_delegated),
        }
    }

    /// Frees `count` slots from `first`, for a discard.
    pub(crate) fn discard(&self, first: usize, count: usize) {
        let end = first.saturating_add(count).min(self.slots.len());
        for index in first..end {
            self.free(index);
        }
    }

    /// Takes slot `index` out now, waiting for its lock.
    pub(crate) fn remove(&self, index: usize) {
        let Some(slot) = self.slots.get(index) else {
            return;
        };
        let lock = self.lock(slot);
        let old = lock.replace(Entry::EMPTY);
        self.drop_entry(old);
    }

    /// Takes every slot out, for a reset of the device: nothing uses it any more.
    pub(crate) fn clear(&self) {
        self.slots.each_leaf(|first, leaf| {
            for index in first..first + leaf.len() {
                self.remove(index);
            }
            self.env.resched();
            true
        });
    }
}

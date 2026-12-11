// SPDX-License-Identifier: GPL-2.0-only

//! One slot: its lock and the delegated free.
//!
//! A free notification comes from the swap core under a spinlock, so it cannot wait for the
//! slot lock. It sets [`Meta::FREE`] instead and leaves the slot to whoever holds the lock.
//! Every path that clears the lock goes through [`Slot::unlock`], which takes the entry off the
//! slot in the same atomic update that clears the bit, so exactly one path frees the entry.
//! Every other update under the lock keeps the control bits, among them the busy bit of a
//! writeback, which only that writeback clears.
//!
//! The lock is taken only in process context: completions in interrupt context hand their
//! work to a work queue first.

use super::atomic::{
    AtomicU64,
    Ordering::{
        AcqRel,
        Acquire,
        Relaxed,
        Release, //
    }, //
};
use super::meta::{
    Entry,
    Meta, //
};

/// What [`Slot::unlock`] did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unlock {
    /// The slot is unlocked.
    Done,
    /// A free was pending: the slot is empty and still locked, and the caller owns the entry.
    /// The caller drops the entry and calls [`Slot::unlock`] again.
    Took(Entry),
}

/// One slot: 16 bytes, all zero when empty.
pub(crate) struct Slot {
    handle: AtomicU64,
    meta: AtomicU64,
}

impl Slot {
    pub(crate) const fn new() -> Slot {
        Slot {
            handle: AtomicU64::new(0),
            meta: AtomicU64::new(0),
        }
    }

    /// The meta word without the lock: a hint for scans, possibly out of date at once.
    pub(crate) fn peek(&self) -> Meta {
        Meta(self.meta.load(Relaxed))
    }

    /// The handle without the lock: a hint for scans, possibly not the entry that
    /// [`Slot::peek`] read.
    pub(crate) fn peek_handle(&self) -> u64 {
        self.handle.load(Relaxed)
    }

    /// Takes the lock if nobody holds it.
    pub(crate) fn try_lock(&self) -> bool {
        let mut old = self.meta.load(Relaxed);
        while old & Meta::LOCK == 0 {
            match self
                .meta
                .compare_exchange_weak(old, old | Meta::LOCK, Acquire, Relaxed)
            {
                Ok(_) => return true,
                Err(now) => old = now,
            }
        }
        false
    }

    /// Asks for a free; returns whether the lock was held, in which case its holder frees.
    ///
    /// A caller that gets `false` tries the lock and, if it gets it, unlocks it.
    pub(crate) fn mark_free(&self) -> bool {
        self.meta.fetch_or(Meta::FREE, AcqRel) & Meta::LOCK != 0
    }

    /// The entry; the caller holds the lock.
    pub(crate) fn entry(&self) -> Entry {
        Entry::unpack(Meta(self.meta.load(Relaxed)), self.handle.load(Relaxed))
    }

    /// Replaces the entry, keeping the control bits; the caller holds the lock.
    pub(crate) fn set(&self, entry: Entry) {
        self.handle.store(entry.handle, Relaxed);
        let bits = entry.pack();
        let mut old = self.meta.load(Relaxed);
        loop {
            let new = old & Meta::CONTROL | bits;
            match self.meta.compare_exchange_weak(old, new, Relaxed, Relaxed) {
                Ok(_) => return,
                Err(now) => old = now,
            }
        }
    }

    /// Sets or clears [`Meta::BUSY`] for a writeback; the caller holds the lock.
    pub(crate) fn set_busy(&self, busy: bool) {
        let mut old = self.meta.load(Relaxed);
        loop {
            let new = if busy {
                old | Meta::BUSY
            } else {
                old & !Meta::BUSY
            };
            match self.meta.compare_exchange_weak(old, new, Relaxed, Relaxed) {
                Ok(_) => return,
                Err(now) => old = now,
            }
        }
    }

    /// Clears the lock unless a free is pending, in which case the entry comes off instead.
    pub(crate) fn unlock(&self) -> Unlock {
        let mut old = self.meta.load(Relaxed);
        loop {
            if old & Meta::FREE == 0 {
                match self
                    .meta
                    .compare_exchange_weak(old, old & !Meta::LOCK, Release, Relaxed)
                {
                    Ok(_) => return Unlock::Done,
                    Err(now) => old = now,
                }
            } else {
                // The handle only changes under the lock, which this path holds.
                let entry = Entry::unpack(Meta(old), self.handle.load(Relaxed));
                let new = old & (Meta::LOCK | Meta::BUSY);
                match self.meta.compare_exchange_weak(old, new, AcqRel, Relaxed) {
                    Ok(_) => {
                        self.handle.store(0, Relaxed);
                        return Unlock::Took(entry);
                    }
                    Err(now) => old = now,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::meta::State;
    use super::*;

    fn pool(handle: u64) -> Entry {
        Entry {
            state: State::Pool,
            handle,
            len: 100,
            ..Entry::EMPTY
        }
    }

    #[test]
    fn the_busy_bit_stays_through_every_change_until_cleared() {
        let slot = Slot::new();
        assert!(slot.try_lock());
        slot.set(pool(7));
        slot.set_busy(true);
        assert_eq!(slot.unlock(), Unlock::Done);
        assert!(slot.peek().busy() && !slot.peek().locked());
        // A store over it and a delegated free keep it.
        assert!(slot.try_lock());
        slot.set(pool(8));
        assert!(slot.mark_free());
        assert_eq!(slot.unlock(), Unlock::Took(pool(8)));
        assert!(slot.peek().busy() && slot.peek().locked() && !slot.peek().freeing());
        assert_eq!(slot.unlock(), Unlock::Done);
        assert_eq!(slot.entry(), Entry::EMPTY);
        assert!(slot.peek().busy());
        // Only the writeback clears it.
        assert!(slot.try_lock());
        slot.set_busy(false);
        assert_eq!(slot.unlock(), Unlock::Done);
        assert_eq!(slot.peek().0, 0);
    }
}

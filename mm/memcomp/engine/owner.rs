// SPDX-License-Identifier: GPL-2.0-only

//! Owners: whom the objects are counted for.
//!
//! An owner stands for one memory cgroup. It is not the cgroup id: an id comes back for a new
//! cgroup soon after the old one goes offline, and objects of the old one would be counted for
//! the new one. Owner numbers are the engine's own 16-bit ids, id 0 being the root.
//!
//! Each owner has a reference count apart from its counters (the counters dip while an object
//! moves, so they cannot tell when an owner is unused). References: the cgroup while it is
//! online, every stored object, every child owner, and a temporary one for each path that is
//! about to store or account. When the cgroup goes offline the owner becomes an orphan; its
//! numbers are reported with its nearest online ancestor, and its id is freed with its last
//! reference.

use core::sync::atomic::{
    AtomicU64 as Counter,
    Ordering::Relaxed as Loose, //
};

use super::atomic::{
    AtomicU32,
    AtomicU64,
    Ordering::{
        AcqRel,
        Acquire,
        Relaxed,
        Release, //
    }, //
};
use super::table::{
    Leaves,
    NoLeaf,
    Table, //
};

/// The root owner: no cgroup, the root cgroup and anything that could not get an owner.
pub(crate) const ROOT: u16 = 0;

const IDS: u32 = 1 << 16;
/// Steps of a walk up the cgroups or the owners; what lies further up counts for the root.
pub(crate) const DEPTH: usize = 64;

// Owner word: references (32 bits), phase (2 bits), parent id (16 bits), writeback busy bit.
const REFS: u64 = 0xffff_ffff;
const PHASE_SHIFT: u32 = 32;
const PHASE: u64 = 3 << PHASE_SHIFT;
const PARENT_SHIFT: u32 = 34;
const BUSY: u64 = 1 << (PARENT_SHIFT + 16);
const FREE: u64 = 0;
const ONLINE: u64 = 1 << PHASE_SHIFT;
const ORPHAN: u64 = 2 << PHASE_SHIFT;

/// The per-owner numbers of `memory.mctrl.stat`, with its key names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnerStat {
    /// Pages in memory (pool objects and same-filled pages).
    pub(crate) comp_pages: u64,
    /// Bytes of those objects.
    pub(crate) comp_size: u64,
    /// Reads of objects in memory.
    pub(crate) comp_fault: u64,
    /// Bytes of objects freed from memory, cumulative.
    pub(crate) comp_drop: u64,
    /// Extents in use.
    pub(crate) wb_exts: u64,
    /// Pages on the backing device.
    pub(crate) wb_pages: u64,
    /// Bytes on the backing device.
    pub(crate) wb_size: u64,
    /// Reads from the backing device.
    pub(crate) wb_fault: u64,
    /// Bytes freed from the backing device, cumulative.
    pub(crate) wb_drop: u64,
}

impl OwnerStat {
    fn add(&mut self, other: &OwnerStat) {
        self.comp_pages += other.comp_pages;
        self.comp_size += other.comp_size;
        self.comp_fault += other.comp_fault;
        self.comp_drop += other.comp_drop;
        self.wb_exts += other.wb_exts;
        self.wb_pages += other.wb_pages;
        self.wb_size += other.wb_size;
        self.wb_fault += other.wb_fault;
        self.wb_drop += other.wb_drop;
    }
}

/// One owner: 80 bytes, all zero when free.
pub(crate) struct Owner {
    word: AtomicU64,
    pub(crate) comp_pages: Counter,
    pub(crate) comp_size: Counter,
    pub(crate) comp_fault: Counter,
    pub(crate) comp_drop: Counter,
    pub(crate) wb_exts: Counter,
    pub(crate) wb_pages: Counter,
    pub(crate) wb_size: Counter,
    pub(crate) wb_fault: Counter,
    pub(crate) wb_drop: Counter,
}

impl Owner {
    pub(crate) const fn new() -> Owner {
        Owner {
            word: AtomicU64::new(FREE),
            comp_pages: Counter::new(0),
            comp_size: Counter::new(0),
            comp_fault: Counter::new(0),
            comp_drop: Counter::new(0),
            wb_exts: Counter::new(0),
            wb_pages: Counter::new(0),
            wb_size: Counter::new(0),
            wb_fault: Counter::new(0),
            wb_drop: Counter::new(0),
        }
    }

    fn counters(&self) -> [&Counter; 9] {
        [
            &self.comp_pages,
            &self.comp_size,
            &self.comp_fault,
            &self.comp_drop,
            &self.wb_exts,
            &self.wb_pages,
            &self.wb_size,
            &self.wb_fault,
            &self.wb_drop,
        ]
    }

    /// The owner's own numbers.
    pub(crate) fn read(&self) -> OwnerStat {
        let [comp_pages, comp_size, comp_fault, comp_drop, wb_exts, wb_pages, wb_size, wb_fault, wb_drop] =
            self.counters().map(|c| c.load(Loose));
        OwnerStat {
            comp_pages,
            comp_size,
            comp_fault,
            comp_drop,
            wb_exts,
            wb_pages,
            wb_size,
            wb_fault,
            wb_drop,
        }
    }
}

/// The owner table.
pub(crate) struct Owners<L: Leaves<Item = Owner>> {
    table: Table<L>,
    /// Ids below have been handed out at least once.
    next: AtomicU32,
    /// Ids that are not free, the root included.
    used: AtomicU32,
    /// Where the next search for a freed id starts.
    hint: AtomicU32,
}

impl<L: Leaves<Item = Owner>> Owners<L> {
    /// Sets up the table with the root owner, which never goes away.
    pub(crate) fn new(leaves: L) -> Result<Owners<L>, NoLeaf> {
        let table = Table::new(leaves);
        table.grow(ROOT as usize)?.word.store(ONLINE | 1, Release);
        Ok(Owners {
            table,
            next: AtomicU32::new(1),
            used: AtomicU32::new(1),
            hint: AtomicU32::new(1),
        })
    }

    /// The owner `id`, if its leaf exists.
    pub(crate) fn get(&self, id: u16) -> Option<&Owner> {
        self.table.get(id as usize)
    }

    /// Takes a reference to `id` if it is online.
    pub(crate) fn tryget(&self, id: u16) -> bool {
        let Some(owner) = self.get(id) else {
            return false;
        };
        let mut old = owner.word.load(Relaxed);
        while old & PHASE == ONLINE {
            match owner
                .word
                .compare_exchange_weak(old, old + 1, Acquire, Relaxed)
            {
                Ok(_) => return true,
                Err(now) => old = now,
            }
        }
        false
    }

    /// Takes another reference to `id`; the caller holds one.
    pub(crate) fn hold(&self, id: u16) {
        if let Some(owner) = self.get(id) {
            owner.word.fetch_add(1, Relaxed);
        }
    }

    /// Marks a writeback of `id` as running; false if one is already. The caller holds a
    /// reference, so the owner is not freed (which clears the bit) before [`Owners::idle`].
    pub(crate) fn busy(&self, id: u16) -> bool {
        self.get(id)
            .is_some_and(|owner| owner.word.fetch_or(BUSY, Acquire) & BUSY == 0)
    }

    /// Ends the writeback that [`Owners::busy`] let run.
    pub(crate) fn idle(&self, id: u16) {
        if let Some(owner) = self.get(id) {
            owner.word.fetch_and(!BUSY, Release);
        }
    }

    /// Drops a reference to `id`; the last one of an orphan frees it, which drops the
    /// reference it held to its parent.
    pub(crate) fn put(&self, id: u16) {
        let mut id = id;
        while let Some(owner) = self.get(id) {
            let old = owner.word.fetch_sub(1, AcqRel);
            if old & REFS != 1 || old & PHASE != ORPHAN {
                return;
            }
            // Nobody can take a new reference to an orphan, so the owner is this path's.
            // Its numbers go to the owner that reports them now, so totals do not drop.
            let parent = (old >> PARENT_SHIFT) as u16;
            let heir = self.get(self.online_ancestor(parent));
            for (i, counter) in owner.counters().into_iter().enumerate() {
                let value = counter.swap(0, Loose);
                if let Some(heir) = heir {
                    heir.counters()[i].fetch_add(value, Loose);
                }
            }
            owner.word.store(FREE, Release);
            self.hint.store(id as u32, Relaxed);
            self.used.fetch_sub(1, Release);
            id = parent;
        }
    }

    /// Gets a free id for a new owner under `parent`, whose reference (held by the caller)
    /// passes to the new owner. The owner starts online with two references: the cgroup's and
    /// the caller's.
    ///
    /// A freed id comes first while there is one, so the ids handed out, which [`Owners::stat`]
    /// walks, stay about as many as the owners alive at once.
    pub(crate) fn claim(&self, parent: u16) -> Option<u16> {
        let word = ONLINE | (parent as u64) << PARENT_SHIFT | 2;
        let used = self.used.fetch_add(1, Acquire);
        if used >= IDS {
            self.used.fetch_sub(1, Relaxed);
            return None;
        }
        // Fewer ids in use than handed out: one of those is free, unless a racing claim takes it.
        let found = if used < self.next.load(Relaxed) {
            self.reuse(word).or_else(|| self.fresh(word))
        } else {
            self.fresh(word).or_else(|| self.reuse(word))
        };
        if found.is_none() {
            self.used.fetch_sub(1, Relaxed);
        }
        found
    }

    /// Claims an id never handed out, making its leaf.
    fn fresh(&self, word: u64) -> Option<u16> {
        loop {
            let next = self.next.load(Relaxed);
            if next >= IDS {
                return None;
            }
            if self
                .next
                .compare_exchange(next, next + 1, Relaxed, Relaxed)
                .is_err()
            {
                continue;
            }
            // Without a leaf the id stays free; a search for a freed id makes the leaf later.
            let owner = self.table.grow(next as usize).ok()?;
            // A search for a freed id may have taken this one already.
            if owner
                .word
                .compare_exchange(FREE, word, AcqRel, Relaxed)
                .is_ok()
            {
                return Some(next as u16);
            }
        }
    }

    /// Claims a freed id, searching from a hint (the last id freed, or the one after the last
    /// id reused); makes leaves that are missing.
    fn reuse(&self, word: u64) -> Option<u16> {
        let next = self.next.load(Relaxed).min(IDS);
        if next <= 1 {
            return None;
        }
        let start = self.hint.load(Relaxed).clamp(1, next - 1);
        // The leaf that could not be made in this search: its other ids are skipped.
        let mut failed = None;
        for id in (start..next).chain(1..start) {
            let leaf = id as usize / L::LEN;
            if failed == Some(leaf) {
                continue;
            }
            let owner = match self.get(id as u16) {
                Some(owner) => owner,
                None => match self.table.grow(id as usize) {
                    Ok(owner) => owner,
                    Err(NoLeaf) => {
                        failed = Some(leaf);
                        continue;
                    }
                },
            };
            if owner
                .word
                .compare_exchange(FREE, word, AcqRel, Relaxed)
                .is_ok()
            {
                // The next search starts after it, not again over the ids just taken.
                self.hint.store(id + 1, Relaxed);
                return Some(id as u16);
            }
        }
        None
    }

    /// The cgroup of `id` went offline (or never got it): `id` becomes an orphan and loses
    /// the cgroup's reference.
    pub(crate) fn offline(&self, id: u16) {
        let Some(owner) = self.get(id) else {
            return;
        };
        if id == ROOT {
            return;
        }
        let mut old = owner.word.load(Relaxed);
        loop {
            if old & PHASE != ONLINE {
                return;
            }
            match owner
                .word
                .compare_exchange_weak(old, old & !PHASE | ORPHAN, AcqRel, Relaxed)
            {
                Ok(_) => break,
                Err(now) => old = now,
            }
        }
        self.put(id);
    }

    /// The numbers of `id` with those of the orphans whose nearest online ancestor it is.
    ///
    /// Not a consistent cut: an orphan freed, or its id reused, during the walk can be missed
    /// or read with another owner's numbers for this one reading.
    pub(crate) fn stat(&self, id: u16) -> OwnerStat {
        let Some(owner) = self.get(id) else {
            return OwnerStat::default();
        };
        let mut stat = owner.read();
        let next = self.next.load(Acquire).min(IDS);
        for other in 1..next {
            let other = other as u16;
            if other == id {
                continue;
            }
            let Some(orphan) = self.get(other) else {
                continue;
            };
            let word = orphan.word.load(Acquire);
            if word & PHASE == ORPHAN && self.online_ancestor((word >> PARENT_SHIFT) as u16) == id {
                stat.add(&orphan.read());
            }
        }
        stat
    }

    /// The memory under the table.
    #[cfg(test)]
    pub(crate) fn leaves(&self) -> &L {
        self.table.leaves()
    }

    /// References, phase (0 free, 1 online, 2 orphan) and parent of `id`, and the ids in use.
    #[cfg(test)]
    pub(crate) fn inspect(&self, id: u16) -> (u64, u64, u16, u32) {
        let word = self.get(id).map_or(0, |o| o.word.load(Relaxed));
        (
            word & REFS,
            (word & PHASE) >> PHASE_SHIFT,
            (word >> PARENT_SHIFT) as u16,
            self.used.load(Relaxed),
        )
    }

    /// The first online owner from `id` up its parents; the root if the chain breaks.
    fn online_ancestor(&self, id: u16) -> u16 {
        let mut id = id;
        for _ in 0..DEPTH {
            let Some(owner) = self.get(id) else {
                break;
            };
            let word = owner.word.load(Acquire);
            match word & PHASE {
                ONLINE => return id,
                ORPHAN => id = (word >> PARENT_SHIFT) as u16,
                _ => break,
            }
        }
        ROOT
    }
}

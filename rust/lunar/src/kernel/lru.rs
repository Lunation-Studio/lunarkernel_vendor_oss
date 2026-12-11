// SPDX-License-Identifier: GPL-2.0

//! Walks over the file LRU of one memcg on one node, taking folios off it in batches.
//!
//! ```ignore
//! // C: lruvec = mem_cgroup_lruvec(memcg, pgdat);
//! // C: spin_lock_irqsave(&lruvec->lru_lock, flags); isolate up to SWAP_CLUSTER_MAX folios;
//! // C: spin_unlock_irqrestore(&lruvec->lru_lock, flags);
//! // C: for each: if (folio_trylock(folio)) { ...; folio_unlock(folio); }
//! // C:           folio_add_lru(folio); folio_put(folio);
//! let lruvec = Lruvec::of(memcg, pgdat);
//! let mut walk = lruvec.walk_file(nr_to_scan);
//! while let Some(batch) = walk.isolate() {
//!     for folio in batch {
//!         if let Some(locked) = folio.try_lock() {
//!             moved += locked.nr_pages();
//!         }
//!     }
//! }
//! ```
//!
//! Task context only, interrupts on or off: dropping a folio puts it back through the per-CPU
//! LRU batches of `folio_add_lru()`, which an interrupt handler must not touch.

use crate::bindings;
use crate::cgroup::MemCgroup;
use crate::mm::{
    Folio,
    PgData, //
};
use core::marker::PhantomData;
use core::ops::Deref;

/// The LRU lists of one memcg on one node (C `struct lruvec`).
pub struct Lruvec<'a> {
    ptr: *mut bindings::lruvec,
    _memcg: PhantomData<&'a MemCgroup>,
}

impl<'a> Lruvec<'a> {
    /// The lists of `memcg` on `node` (C `mem_cgroup_lruvec()`).
    pub fn of(memcg: &'a MemCgroup, node: &'a PgData) -> Self {
        // SAFETY: both borrows keep the memcg and the node live; the lookup reads fixed fields.
        let ptr = unsafe { bindings::memcg_lruvec(memcg.as_ptr(), node.as_ptr()) };
        Self {
            ptr,
            _memcg: PhantomData,
        }
    }

    /// File pages on the lists: `NR_ACTIVE_FILE` plus `NR_INACTIVE_FILE`, a snapshot of the
    /// lruvec counters.
    pub fn file_pages(&self) -> usize {
        // SAFETY: the memcg keeps its lruvec; the counters are read with atomics.
        unsafe { bindings::lruvec_file_pages(self.ptr) }
    }

    /// Whether the pages are on the multi-gen LRU (C `lrugen.enabled`).
    pub fn is_lru_gen(&self) -> bool {
        // SAFETY: the memcg keeps its lruvec.
        unsafe { bindings::lruvec_lru_gen(self.ptr) }
    }

    /// Starts a walk that scans at most `max_pages` pages of the file lists: the inactive list
    /// then the active one, or the multi-gen LRU from its oldest generation, as
    /// [`is_lru_gen`](Self::is_lru_gen) says now.
    pub fn walk_file(&self, max_pages: usize) -> FileWalk<'a> {
        FileWalk {
            lruvec: self.ptr,
            state: bindings::lunar_lru_walk {
                max_scan: max_pages,
                scanned: 0,
                not_lru: 0,
                raced: 0,
                seq: 0,
                lru: 0,
                zone: 0,
                mglru: self.is_lru_gen(),
                started: false,
                done: false,
            },
            _memcg: PhantomData,
        }
    }
}

/// A walk over a file LRU; see [`Lruvec::walk_file`].
pub struct FileWalk<'a> {
    lruvec: *mut bindings::lruvec,
    state: bindings::lunar_lru_walk,
    _memcg: PhantomData<&'a MemCgroup>,
}

/// What a walk has seen so far.
#[derive(Clone, Copy, Debug, Default)]
pub struct WalkStats {
    /// Pages looked at.
    pub scanned: usize,
    /// Folios left in place because someone else was taking them off the LRU.
    pub not_lru: usize,
    /// Folios left in place because they were freed or isolated while being taken.
    pub raced: usize,
}

impl FileWalk<'_> {
    /// Takes the next batch, up to 32 folios (C `SWAP_CLUSTER_MAX`), off the lists under the
    /// LRU lock, with interrupts off while it holds the lock; `None` once the walk is over.
    pub fn isolate(&mut self) -> Option<Isolated> {
        let mut folios = [core::ptr::null_mut(); bindings::LUNAR_LRU_BATCH as usize];
        // SAFETY: the memcg borrow keeps the lruvec; the state belongs to this walk; folios has
        // room for LUNAR_LRU_BATCH entries.
        let nr = unsafe {
            bindings::lru_isolate_file(self.lruvec, &mut self.state, folios.as_mut_ptr())
        };
        let len = usize::try_from(nr).ok()?;
        Some(Isolated {
            folios,
            next: 0,
            len,
        })
    }

    /// What the walk has seen so far.
    pub fn stats(&self) -> WalkStats {
        WalkStats {
            scanned: self.state.scanned,
            not_lru: self.state.not_lru,
            raced: self.state.raced,
        }
    }
}

/// One batch of folios taken off the LRU. Iterating hands out each folio; the folios that are
/// not handed out go back on the LRU when the batch drops.
pub struct Isolated {
    folios: [*mut bindings::folio; bindings::LUNAR_LRU_BATCH as usize],
    next: usize,
    len: usize,
}

impl Iterator for Isolated {
    type Item = IsolatedFolio;

    fn next(&mut self) -> Option<IsolatedFolio> {
        if self.next == self.len {
            return None;
        }
        let folio = self.folios[self.next];
        self.next += 1;
        Some(IsolatedFolio(folio))
    }
}

impl Drop for Isolated {
    fn drop(&mut self) {
        for folio in self.by_ref() {
            drop(folio);
        }
    }
}

/// A folio off the LRU with a reference of its own. Dropping it puts the folio back on the
/// LRU and drops the reference (C `folio_add_lru()`, `folio_put()`); task context only.
pub struct IsolatedFolio(*mut bindings::folio);

impl IsolatedFolio {
    /// Locks the folio if no one holds its lock (C `folio_trylock()`).
    pub fn try_lock(&self) -> Option<LockedFolio<'_>> {
        // SAFETY: this value holds a reference to the folio.
        if !unsafe { bindings::folio_trylock(self.0) } {
            return None;
        }
        Some(LockedFolio(self))
    }
}

impl Deref for IsolatedFolio {
    type Target = Folio;

    fn deref(&self) -> &Folio {
        // SAFETY: this value holds a reference to the folio.
        unsafe { Folio::from_raw(self.0) }
    }
}

impl Drop for IsolatedFolio {
    fn drop(&mut self) {
        // SAFETY: the folio is off the LRU with the reference this value owns.
        unsafe { bindings::folio_putback_lru(self.0) };
    }
}

/// An isolated folio whose lock this value holds; dropping it unlocks the folio.
pub struct LockedFolio<'a>(&'a IsolatedFolio);

/// Moves folio charges away from one memcg while folio statistics updaters take the memcg's
/// move lock. Only android16-6.12 hands one out, from `MemCgroup::move_charges()`; 6.18 no
/// longer moves charges.
pub struct ChargeMover<'a> {
    pub(crate) memcg: &'a MemCgroup,
}

impl LockedFolio<'_> {
    pub(crate) fn as_ptr(&self) -> *mut bindings::folio {
        self.0 .0
    }
}

impl Deref for LockedFolio<'_> {
    type Target = Folio;

    fn deref(&self) -> &Folio {
        self.0
    }
}

impl Drop for LockedFolio<'_> {
    fn drop(&mut self) {
        // SAFETY: this value took the lock in try_lock.
        unsafe { bindings::folio_unlock(self.as_ptr()) };
    }
}

impl<'a> ChargeMover<'a> {
    /// The memcg whose charges this mover moves.
    pub fn memcg(&self) -> &'a MemCgroup {
        self.memcg
    }
}

/// One of the four evictable LRU lists (C `enum lru_list`, counted by the `NR_*_ANON` and
/// `NR_*_FILE` node statistics).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    /// `LRU_INACTIVE_ANON`.
    InactiveAnon,
    /// `LRU_ACTIVE_ANON`.
    ActiveAnon,
    /// `LRU_INACTIVE_FILE`.
    InactiveFile,
    /// `LRU_ACTIVE_FILE`.
    ActiveFile,
}

impl Lruvec<'_> {
    /// Pages on one list, a snapshot of the lruvec counter (C `lruvec_page_state(lruvec,
    /// NR_LRU_BASE + lru)`).
    ///
    /// ```ignore
    /// // C: anon = lruvec_page_state(lruvec, NR_ACTIVE_ANON) +
    /// // C:        lruvec_page_state(lruvec, NR_INACTIVE_ANON);
    /// let anon = lruvec.pages(List::ActiveAnon) + lruvec.pages(List::InactiveAnon);
    /// ```
    pub fn pages(&self, list: List) -> usize {
        let item = match list {
            List::InactiveAnon => bindings::node_stat_item_NR_INACTIVE_ANON,
            List::ActiveAnon => bindings::node_stat_item_NR_ACTIVE_ANON,
            List::InactiveFile => bindings::node_stat_item_NR_INACTIVE_FILE,
            List::ActiveFile => bindings::node_stat_item_NR_ACTIVE_FILE,
        };
        // SAFETY: the memcg keeps its lruvec; the counter is read with READ_ONCE.
        unsafe { bindings::lruvec_page_state(self.ptr, item) as usize }
    }
}

/// How [`MemCgroup::reclaim`] reclaims: the `reclaim_options` and `swappiness` of C
/// `try_to_free_mem_cgroup_pages()`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Reclaim {
    /// Anonymous pages may be swapped out (C `MEMCG_RECLAIM_MAY_SWAP`).
    pub swap: bool,
    /// Proactive reclaim, as `memory.reclaim` does (C `MEMCG_RECLAIM_PROACTIVE`).
    pub proactive: bool,
    /// The swappiness to use instead of the memcg's own; a value above
    /// [`MAX_SWAPPINESS`](crate::mm::MAX_SWAPPINESS) counts as `MAX_SWAPPINESS`.
    pub swappiness: Option<u32>,
}

impl MemCgroup {
    /// Reclaims about `pages` pages, at least 32 (C `SWAP_CLUSTER_MAX`), from this memcg and
    /// its descendants, with `GFP_KERNEL` (C `try_to_free_mem_cgroup_pages()`). Returns the
    /// pages reclaimed. Process context; sleeps and may write back or swap.
    ///
    /// ```ignore
    /// // C: int swappiness = MAX_SWAPPINESS;
    /// // C: nr = try_to_free_mem_cgroup_pages(memcg, window, GFP_KERNEL,
    /// // C:         MEMCG_RECLAIM_MAY_SWAP | MEMCG_RECLAIM_PROACTIVE, &swappiness);
    /// let nr = memcg.reclaim(window, Reclaim {
    ///     swap: true,
    ///     proactive: true,
    ///     swappiness: Some(MAX_SWAPPINESS),
    /// });
    /// ```
    pub fn reclaim(&self, pages: usize, how: Reclaim) -> usize {
        let mut options = 0;
        if how.swap {
            options |= bindings::MEMCG_RECLAIM_MAY_SWAP;
        }
        if how.proactive {
            options |= bindings::MEMCG_RECLAIM_PROACTIVE;
        }
        // At most MAX_SWAPPINESS (200), which fits.
        let mut swappiness = how
            .swappiness
            .map(|value| value.min(crate::mm::MAX_SWAPPINESS) as crate::ffi::c_int);
        let swappiness = match swappiness.as_mut() {
            Some(value) => value as *mut crate::ffi::c_int,
            None => core::ptr::null_mut(),
        };
        // SAFETY: the borrow keeps the memcg live; reclaim reads the swappiness only during the
        // call.
        unsafe {
            bindings::try_to_free_mem_cgroup_pages(
                self.as_ptr(),
                pages as crate::ffi::c_ulong,
                bindings::GFP_KERNEL,
                options,
                swappiness,
            ) as usize
        }
    }
}

/// Wraps a folio that the caller took off its LRU, for the crate's other isolation paths. A
/// free function rather than a visible field, so that the type's debug info and the CRCs of the
/// exports that name it stay as they were.
///
/// # Safety
///
/// The folio is off the LRU and the caller hands over a reference of its own.
#[allow(
    dead_code,
    reason = "only the android16-6.12 page cache calls it; android17-6.18 builds the module without it"
)]
pub(crate) unsafe fn isolated(folio: *mut bindings::folio) -> IsolatedFolio {
    IsolatedFolio(folio)
}

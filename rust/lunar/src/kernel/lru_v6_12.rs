// SPDX-License-Identifier: GPL-2.0

//! Moving folio charges to the root memcg: android16-6.12 only (6.18 no longer moves
//! charges).

use crate::bindings;
use crate::cgroup::MemCgroup;
use crate::error::{
    to_result,
    Result, //
};
use crate::lru::{
    ChargeMover,
    LockedFolio, //
};

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl MemCgroup {
    /// Runs `f` with a mover of this memcg's folio charges. Around it the memcg counts as
    /// moving (C `moving_account`), so folio statistics updaters take its move lock, and the
    /// updaters that started before have finished: the v1 charge mover does the same. Sleeps.
    ///
    /// ```ignore
    /// // C: atomic_inc(&memcg->moving_account);
    /// // C: synchronize_rcu();
    /// // C: ...move folios...
    /// // C: atomic_dec(&memcg->moving_account);
    /// let moved = memcg.move_charges(|mover| {
    ///     mover.to_root(&locked).is_ok()
    /// });
    /// ```
    pub fn move_charges<R>(&self, f: impl FnOnce(&ChargeMover<'_>) -> R) -> R {
        // SAFETY: the memcg is borrowed live; the end below pairs with this begin.
        unsafe { bindings::memcg_move_begin(self.as_ptr()) };
        let result = f(&ChargeMover { memcg: self });
        // SAFETY: pairs with the begin above.
        unsafe { bindings::memcg_move_end(self.as_ptr()) };
        result
    }
}

impl ChargeMover<'_> {
    /// Moves the folio's charge to the root memcg and uncharges this memcg and its parents
    /// (C `mem_cgroup_move_account()`, then `mem_cgroup_cancel_charge()`, as the v1 charge
    /// mover does). `EINVAL` when the folio is not charged to this memcg, the memcg is the
    /// root, interrupts are off, or the folio is a file folio that truncation already took out
    /// of the page cache or one of PMD size (whose THP counter the move would leave behind).
    ///
    /// ```ignore
    /// // C: if (!mem_cgroup_move_account(folio, folio_test_large(folio), memcg,
    /// // C:                              root_mem_cgroup)) {
    /// // C:         mem_cgroup_cancel_charge(memcg, folio_nr_pages(folio));
    /// // C:         moved += folio_nr_pages(folio);
    /// // C: }
    /// if mover.to_root(&locked).is_ok() {
    ///     moved += locked.nr_pages();
    /// }
    /// ```
    pub fn to_root(&self, folio: &LockedFolio<'_>) -> Result {
        // SAFETY: the folio is off the LRU and locked by its holder; the memcg is borrowed
        // live and counts as moving while this mover exists.
        to_result(unsafe {
            bindings::folio_move_charge_to_root(folio.as_ptr(), self.memcg.as_ptr())
        })
    }
}

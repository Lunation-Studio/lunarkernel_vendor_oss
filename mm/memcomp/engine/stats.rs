// SPDX-License-Identifier: GPL-2.0-only

//! Engine-wide counters and the snapshot that the sysfs files print.
//!
//! This file uses only `core`, so the node tests can include it on its own. Every counter is a
//! relaxed atomic: a snapshot is not a consistent cut, as with the zram counters it replaces.

use core::sync::atomic::{
    AtomicU64,
    Ordering::Relaxed, //
};

/// Defines [`Stats`], one atomic per counted field of [`Snapshot`], and copies them out.
macro_rules! counters {
    ($($name:ident,)*) => {
        /// The counters the engine updates; each field has the same name in [`Snapshot`].
        #[derive(Default)]
        pub(crate) struct Stats {
            $(pub(crate) $name: AtomicU64,)*
        }

        impl Stats {
            /// Copies every counter into `snap`, leaving the fields the engine does not count.
            pub(crate) fn read(&self, snap: &mut Snapshot) {
                $(snap.$name = self.$name.load(Relaxed);)*
            }
        }
    };
}

/// One reading of the engine's numbers.
///
/// The first group has the names of the memcomp `events` keys; the engine fills the ones it
/// does not count (`enabled`, `comp_ctx_count`, `huge_class`) from its state. The size of the
/// zsmalloc pool (the third number of `stat`, `mem_used_total` in `mm_stat`) is not here: the
/// kernel side, which owns the pool, reads it from zsmalloc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// 1 once the engine is set up for the device.
    pub(crate) enabled: u64,
    /// Compression streams.
    pub(crate) comp_ctx_count: u64,
    /// Pages the compressor failed on.
    pub(crate) compress_fail: u64,
    /// Pages stored raw because they did not compress below the huge class size.
    pub(crate) incompressible: u64,
    /// First zsmalloc allocations (the one that does not sleep) that failed.
    pub(crate) zs_fast_fail: u64,
    /// Second allocations, which may sleep.
    pub(crate) zs_retry: u64,
    /// Second allocations that succeeded.
    pub(crate) zs_retry_success: u64,
    /// Second allocations that failed.
    pub(crate) zs_retry_fail: u64,
    /// Stores that failed for want of a zsmalloc object.
    pub(crate) zs_fail: u64,
    /// Stores that got an object but failed anyway: the page compressed longer the second time.
    pub(crate) zs_alloc_other_fail: u64,
    /// The huge class size of the pool (the `zs_huge_class_size` key).
    pub(crate) huge_class: u64,
    /// Raw stores, cumulative.
    pub(crate) raw_store: u64,
    /// Pages stored raw now.
    pub(crate) raw_pages: u64,
    /// Same-filled pages now.
    pub(crate) samefill_pages: u64,
    /// Stores from kswapd that succeeded.
    pub(crate) bg_store_ok: u64,
    /// Stores from kswapd that failed.
    pub(crate) bg_store_fail: u64,
    /// Stores from direct reclaim that succeeded.
    pub(crate) direct_store_ok: u64,
    /// Stores from direct reclaim that failed.
    pub(crate) direct_store_fail: u64,
    /// Stores from anywhere else (proactive memcg reclaim, `MADV_PAGEOUT`) that succeeded.
    pub(crate) pageout_store_ok: u64,
    /// Stores from anywhere else that failed.
    pub(crate) pageout_store_fail: u64,
    /// Reads of an object from the backing device.
    pub(crate) swapped_read_io: u64,
    /// Failed reads from the backing device.
    pub(crate) swapped_read_error: u64,
    /// Objects on the backing device now.
    pub(crate) swapped_entries: u64,
    /// Slots read while swapoff runs.
    pub(crate) swapoff_entries: u64,
    /// Backing device reads while swapoff runs.
    pub(crate) swapoff_read_io: u64,
    /// Failed slot reads while swapoff runs.
    pub(crate) swapoff_fail: u64,
    /// Pages stored now, written back ones included.
    pub(crate) pages: u64,
    /// Compressed bytes stored now, written back ones included; a raw page counts a page.
    pub(crate) compressed: u64,
    /// Compressed bytes on the backing device now.
    pub(crate) wb_bytes: u64,
    /// Extents of the backing device in use now.
    pub(crate) wb_extents: u64,
    /// Objects that failed to decompress.
    pub(crate) decompress_fail: u64,
    /// Stores that failed for want of a slot table leaf.
    pub(crate) leaf_fail: u64,
    /// Frees that a free notification handed to the holder of the slot lock.
    pub(crate) free_delegated: u64,
    /// Stores counted for the root owner because no owner could be set up for their cgroup (no
    /// id left, or no memory for an owner leaf).
    pub(crate) owner_exhausted: u64,
}

counters! {
    compress_fail,
    incompressible,
    zs_fast_fail,
    zs_retry,
    zs_retry_success,
    zs_retry_fail,
    zs_fail,
    zs_alloc_other_fail,
    raw_store,
    raw_pages,
    samefill_pages,
    bg_store_ok,
    bg_store_fail,
    direct_store_ok,
    direct_store_fail,
    pageout_store_ok,
    pageout_store_fail,
    swapped_read_io,
    swapped_read_error,
    swapped_entries,
    swapoff_entries,
    swapoff_read_io,
    swapoff_fail,
    pages,
    compressed,
    wb_bytes,
    wb_extents,
    decompress_fail,
    leaf_fail,
    free_delegated,
    owner_exhausted,
}

/// Adds `n` to `counter`.
pub(crate) fn add(counter: &AtomicU64, n: u64) {
    counter.fetch_add(n, Relaxed);
}

/// Takes `n` from `counter`.
pub(crate) fn sub(counter: &AtomicU64, n: u64) {
    counter.fetch_sub(n, Relaxed);
}

/// Adds one to `counter`.
pub(crate) fn inc(counter: &AtomicU64) {
    add(counter, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_copies_counters_and_keeps_the_rest() {
        let stats = Stats::default();
        inc(&stats.zs_retry);
        add(&stats.pages, 3);
        sub(&stats.pages, 1);
        let mut snap = Snapshot {
            enabled: 1,
            comp_ctx_count: 8,
            ..Snapshot::default()
        };
        stats.read(&mut snap);
        assert_eq!(snap.zs_retry, 1);
        assert_eq!(snap.pages, 2);
        assert_eq!(snap.enabled, 1);
        assert_eq!(snap.comp_ctx_count, 8);
    }
}

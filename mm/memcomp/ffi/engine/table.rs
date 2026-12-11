// SPDX-License-Identifier: GPL-2.0-only

//! The leaf memory of the engine's tables: a top array of leaf pointers and a zeroed page for
//! each leaf.
//!
//! A store that needs a leaf takes the spare leaf of its CPU, a zeroed page that a work item
//! made in process context, where it may reclaim. With no spare it allocates one in place,
//! without I/O or retries; a store from reclaim runs with `PF_MEMALLOC` and may take that one
//! from the reserves. Taking a spare asks the work item to fill every CPU's empty spare again.
//! A pass whose allocation fails for one CPU still fills the others, and queues a few delayed
//! passes for the CPUs left empty; the next store that makes a leaf allows a few more.
//! Slot and owner leaves are both plain zeroed pages, so one spare per CPU serves both tables.

use core::ptr::{
    null_mut,
    NonNull, //
};
use core::slice;
use core::sync::atomic::{
    AtomicPtr,
    AtomicUsize,
    Ordering::{
        AcqRel,
        Acquire,
        Relaxed,
        Release, //
    }, //
};

use lunar::cpu::{
    possible_cpus,
    PossibleCpu, //
};
use lunar::prelude::*;
use lunar::sync::PreemptGuard;
use lunar::time::msecs_to_jiffies;
use lunar::workqueue::{
    DelayedWorkFn,
    StaticDelayedWork,
    WorkContext, //
};

use crate::engine::table::Leaves;
use crate::ffi::generated::{
    memcomp_leaf_alloc,
    memcomp_leaf_free,
    memcomp_spare_alloc, //
};
use crate::ffi::PAGE;

/// The delay of a refill pass after one that left a CPU without a spare, in milliseconds.
const RETRY_MS: c_uint = 250;

/// Delayed passes after a pass that left a CPU without a spare, until a store asks again.
const RETRIES: usize = 8;

/// A table's leaves; dropping it frees every published leaf.
pub(crate) struct KernelLeaves<T> {
    tops: KVVec<AtomicPtr<T>>,
}

impl<T> KernelLeaves<T> {
    /// A table with room for `items` items and no leaf yet.
    pub(crate) fn new(items: usize) -> Result<KernelLeaves<T>> {
        let count = items.div_ceil(<Self as Leaves>::LEN);
        let mut tops = KVVec::with_capacity(count, GFP_KERNEL)?;
        for _ in 0..count {
            tops.push(AtomicPtr::new(null_mut()), GFP_KERNEL)?;
        }
        Ok(KernelLeaves { tops })
    }

    /// The items of the leaf at `leaf`.
    ///
    /// # Safety
    ///
    /// `leaf` is a published leaf of this table, which keeps it until it drops.
    unsafe fn items(&self, leaf: *mut T) -> &[T] {
        // SAFETY: a leaf is a zeroed page that holds LEN items, and a zeroed item is valid.
        unsafe { slice::from_raw_parts(leaf, <Self as Leaves>::LEN) }
    }
}

impl<T> Leaves for KernelLeaves<T> {
    type Item = T;
    type Leaf = Leaf<T>;

    const LEN: usize = PAGE / size_of::<T>();

    fn tops(&self) -> usize {
        self.tops.len()
    }

    fn get(&self, top: usize) -> Option<&[T]> {
        let leaf = self.tops[top].load(Acquire);
        // SAFETY: a non-null top is a published leaf.
        (!leaf.is_null()).then(|| unsafe { self.items(leaf) })
    }

    fn publish(&self, top: usize, leaf: Leaf<T>) -> Result<&[T], Leaf<T>> {
        let ptr = leaf.0.as_ptr();
        match self.tops[top].compare_exchange(null_mut(), ptr, AcqRel, Acquire) {
            // SAFETY: the leaf is published now and belongs to the table.
            Ok(_) => Ok(unsafe { self.items(ptr) }),
            Err(_) => Err(leaf),
        }
    }

    // The swap is atomic, so the spare is taken once even if the task moves meanwhile.
    fn take_spare(&self) -> Option<Leaf<T>> {
        let pin = PreemptGuard::new();
        // Acquire: the page was zeroed before the work item put it there.
        let leaf = SPARE.this(&pin).swap(0, Acquire);
        drop(pin);
        NonNull::new(leaf as *mut T).map(Leaf)
    }

    fn put_spare(&self, leaf: Leaf<T>) -> Option<Leaf<T>> {
        let pin = PreemptGuard::new();
        let spare = SPARE.this(&pin);
        let put = spare.compare_exchange(0, leaf.0.as_ptr() as usize, Release, Relaxed);
        drop(pin);
        put.err().map(|_| leaf)
    }

    // Cheap and idempotent: queueing a pending work item does nothing.
    fn refill(&self) {
        RETRY.store(0, Relaxed);
        REFILL.schedule(0);
    }

    fn alloc(&self) -> Option<Leaf<T>> {
        // SAFETY: the helper allocates a zeroed page or returns NULL.
        NonNull::new(unsafe { memcomp_leaf_alloc() }.cast()).map(Leaf)
    }

    fn free(&self, leaf: Leaf<T>) {
        // SAFETY: an unpublished leaf is a page that nothing else refers to.
        unsafe { memcomp_leaf_free(leaf.0.as_ptr().cast()) }
    }
}

impl<T> Drop for KernelLeaves<T> {
    fn drop(&mut self) {
        for top in self.tops.iter() {
            let leaf = top.load(Relaxed);
            if !leaf.is_null() {
                // SAFETY: the table is going, and with it every reference into its leaves.
                unsafe { memcomp_leaf_free(leaf.cast()) }
            }
        }
    }
}

/// A leaf page that is not published.
pub(crate) struct Leaf<T>(NonNull<T>);

/// The work item that fills the spare leaves.
pub(crate) struct Refill;

impl DelayedWorkFn for Refill {
    /// Fills every possible CPU's empty spare in one run, so that a refill asked for while the
    /// item is pending is not lost. A failed allocation leaves that CPU empty and goes on; a pass
    /// that left one empty queues the next after a delay, up to `RETRIES` passes in a row.
    /// Process context, no lock held.
    fn run(&self, context: &WorkContext<'_>) {
        let mut empty = false;
        for cpu in possible_cpus().filter_map(PossibleCpu::new) {
            let spare = SPARE.on(cpu);
            if spare.load(Relaxed) != 0 {
                continue;
            }
            // SAFETY: the helper allocates a zeroed page, which may sleep, or returns NULL.
            let leaf = unsafe { memcomp_spare_alloc() } as usize;
            if leaf == 0 {
                empty = true;
                continue;
            }
            // Release: the page is seen zeroed by the store that takes it.
            if spare.compare_exchange(0, leaf, Release, Relaxed).is_err() {
                // SAFETY: the page was never a spare or a leaf.
                unsafe { memcomp_leaf_free(leaf as *mut c_void) }
            }
        }
        if !empty {
            RETRY.store(0, Relaxed);
        } else if RETRY.fetch_add(1, Relaxed) < RETRIES {
            // Reset cancels a queued pass and waits for a running one (`free_spares`).
            context.schedule(msecs_to_jiffies(RETRY_MS));
        }
    }
}

lunar::per_cpu! {
    SPARE {
        type: AtomicUsize,
        init: AtomicUsize::new(0),
    },
}

/// Fills the spare leaves; queued on the first use of every spare.
static REFILL: StaticDelayedWork<Refill> = StaticDelayedWork::new(Refill);

/// Delayed refill passes since a store last asked for one.
static RETRY: AtomicUsize = AtomicUsize::new(0);

/// Sets up the work item; module init, before any engine.
pub(crate) fn init() -> Result {
    REFILL.init()
}

/// Asks for every CPU's spare leaf to be made, ahead of the first stores.
pub(crate) fn fill_spares() {
    RETRY.store(0, Relaxed);
    REFILL.schedule(0);
}

/// Frees every spare leaf once no engine is left to use them or to ask for more: the reset,
/// after the engine is unpublished. Process context.
pub(crate) fn free_spares() {
    REFILL.cancel_sync();
    for cpu in possible_cpus().filter_map(PossibleCpu::new) {
        let leaf = SPARE.on(cpu).swap(0, Acquire);
        if leaf != 0 {
            // SAFETY: a spare is a page that nothing else refers to.
            unsafe { memcomp_leaf_free(leaf as *mut c_void) }
        }
    }
}

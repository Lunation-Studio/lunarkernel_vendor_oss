// SPDX-License-Identifier: GPL-2.0-only

//! Two-level tables that only grow: a top array of leaf pointers and leaves made on first use.
//!
//! A leaf, once published, stays until the table goes (device reset, when nothing uses it), so
//! a lookup is one acquire load of the top pointer: no RCU, no reclaim race. The cost is that
//! the leaves cover the highest range ever used, which is never more than a full table.

/// The memory of a table, kept by the kernel side: leaf pages, the spare leaf of each CPU and
/// the publication of a leaf in the top array.
pub(crate) trait Leaves {
    /// What a leaf holds an array of; all-zero memory is a valid, empty item.
    type Item;
    /// A leaf that is allocated and not published.
    type Leaf;

    /// Items per leaf.
    const LEN: usize;

    /// Entries of the top array.
    fn tops(&self) -> usize;

    /// The published leaf at `top` (acquire), if any; `top` is below [`Leaves::tops`].
    fn get(&self, top: usize) -> Option<&[Self::Item]>;

    /// Publishes `leaf` at `top` (release) unless another leaf got there first, in which case
    /// `leaf` comes back.
    fn publish(&self, top: usize, leaf: Self::Leaf) -> Result<&[Self::Item], Self::Leaf>;

    /// Takes this CPU's spare leaf, safe against migration.
    fn take_spare(&self) -> Option<Self::Leaf>;

    /// Gives a leaf back as this CPU's spare; it comes back when the CPU already has one.
    fn put_spare(&self, leaf: Self::Leaf) -> Option<Self::Leaf>;

    /// Asks for this CPU's spare to be made again later, outside the caller's context, if it
    /// has none.
    fn refill(&self);

    /// Allocates a zeroed leaf; may sleep, but does no I/O, does not retry and does not warn
    /// (`GFP_NOIO | __GFP_NORETRY | __GFP_NOWARN`). The caller holds no lock.
    fn alloc(&self) -> Option<Self::Leaf>;

    /// Frees a leaf that was never published.
    fn free(&self, leaf: Self::Leaf);
}

/// No leaf could be had.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoLeaf;

/// A two-level table over a [`Leaves`] store.
pub(crate) struct Table<L: Leaves> {
    leaves: L,
}

impl<L: Leaves> Table<L> {
    pub(crate) fn new(leaves: L) -> Table<L> {
        Table { leaves }
    }

    /// The memory under the table.
    pub(crate) fn leaves(&self) -> &L {
        &self.leaves
    }

    /// Items the top array can address.
    pub(crate) fn len(&self) -> usize {
        self.leaves.tops() * L::LEN
    }

    /// The item at `index`, if its leaf exists.
    pub(crate) fn get(&self, index: usize) -> Option<&L::Item> {
        let top = index / L::LEN;
        if top >= self.leaves.tops() {
            return None;
        }
        self.leaves.get(top)?.get(index % L::LEN)
    }

    /// The item at `index`, making its leaf if needed: this CPU's spare leaf first, then one
    /// allocation, which may sleep. Either way the spare is made again later.
    pub(crate) fn grow(&self, index: usize) -> Result<&L::Item, NoLeaf> {
        let top = index / L::LEN;
        if top >= self.leaves.tops() {
            return Err(NoLeaf);
        }
        if let Some(leaf) = self.leaves.get(top) {
            return leaf.get(index % L::LEN).ok_or(NoLeaf);
        }
        let spare = self.leaves.take_spare();
        self.leaves.refill();
        let leaf = match spare {
            Some(leaf) => leaf,
            None => self.leaves.alloc().ok_or(NoLeaf)?,
        };
        let items = match self.leaves.publish(top, leaf) {
            Ok(items) => items,
            Err(lost) => {
                if let Some(extra) = self.leaves.put_spare(lost) {
                    self.leaves.free(extra);
                }
                self.leaves.get(top).ok_or(NoLeaf)?
            }
        };
        items.get(index % L::LEN).ok_or(NoLeaf)
    }

    /// Calls `f` with the first index of every published leaf and the leaf, in index order,
    /// until it returns false.
    pub(crate) fn each_leaf(&self, mut f: impl FnMut(usize, &[L::Item]) -> bool) {
        for top in 0..self.leaves.tops() {
            if let Some(leaf) = self.leaves.get(top) {
                if !f(top * L::LEN, leaf) {
                    return;
                }
            }
        }
    }
}

// SPDX-License-Identifier: GPL-2.0-only

//! Extents of the backing device: [`SIZE`] bytes each, holding objects of one owner packed back
//! to back, and the word that tracks each extent.
//!
//! While an object is on the backing device, its slot handle is its position: the extent number
//! shifted by [`SHIFT`], with the byte offset in the extent in the low bits.
//!
//! The word of an extent counts its live objects (slots that hold them as `Disk`) and its
//! references, and names its owner. A writeback holds one reference from the allocation of the
//! extent until its completion has handled every slot it took, so the extent stays while its
//! objects are being turned live one slot lock at a time. A read holds one while it reads. The
//! extent goes back to the disk only through the update that takes both counts to zero, which
//! also clears the word: exactly one path gives it back, and a free extent's word is zero.

use super::atomic::{
    AtomicU64,
    Ordering::{
        AcqRel,
        Acquire,
        Relaxed, //
    }, //
};

/// log2 of the extent size.
pub(crate) const SHIFT: u32 = 15;

/// The extent size in bytes: 32 KiB.
pub(crate) const SIZE: usize = 1 << SHIFT;

/// The most slots that the write of one extent takes; an extent of small objects holds fewer.
pub(crate) const OBJECTS: usize = 512;

const LIVE: u64 = 0xffff;
const REF_SHIFT: u32 = 16;
const REF: u64 = 1 << REF_SHIFT;
const REFS: u64 = 0xffff << REF_SHIFT;
const OWNER_SHIFT: u32 = 32;

// Live objects never pass the slots that one write takes.
const _: () = assert!(OBJECTS as u64 <= LIVE);

/// The extents of a backing device, kept by the kernel side.
pub(crate) trait Backing {
    /// The word of each extent; zero for a free one.
    fn words(&self) -> &[AtomicU64];

    /// Takes a free extent; any context.
    fn alloc(&self) -> Option<u32>;

    /// Gives back extent `eid`, whose word is zero again; any context, no sleep.
    fn release(&self, eid: u32);
}

/// What an update of an extent word did, for the caller to account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Change {
    /// The first object turned live: the owner uses one more extent.
    pub(crate) first: bool,
    /// The last live object went: the owner uses one extent fewer.
    pub(crate) last: bool,
    /// Both counts reached zero and the word was cleared: the caller gives the extent back.
    pub(crate) free: bool,
}

/// The position of byte `offset` of extent `eid`.
pub(crate) fn position(eid: u32, offset: usize) -> u64 {
    u64::from(eid) << SHIFT | (offset & (SIZE - 1)) as u64
}

/// The extent of a position.
pub(crate) fn eid(pos: u64) -> u32 {
    (pos >> SHIFT) as u32
}

/// The byte offset of a position in its extent.
pub(crate) fn offset(pos: u64) -> usize {
    pos as usize & (SIZE - 1)
}

/// A slot that a write took, with the offset of its object in the extent.
pub(crate) fn taken(index: usize, offset: usize) -> u64 {
    (index as u64) << SHIFT | (offset & (SIZE - 1)) as u64
}

/// The slot and the offset of an entry of [`taken`].
pub(crate) fn untake(entry: u64) -> (usize, usize) {
    ((entry >> SHIFT) as usize, entry as usize & (SIZE - 1))
}

/// Starts a newly allocated extent of `owner` with the writer's reference; false if its word is
/// not zero, which only a bug can cause: the caller then leaves the extent alone for good.
pub(crate) fn start(word: &AtomicU64, owner: u16) -> bool {
    let new = u64::from(owner) << OWNER_SHIFT | REF;
    word.compare_exchange(0, new, Acquire, Relaxed).is_ok()
}

/// One more live object; the caller holds a reference.
pub(crate) fn live_up(word: &AtomicU64) -> Change {
    let old = update(word, |old| (old & LIVE != LIVE).then(|| old + 1));
    Change {
        first: old.is_some_and(|old| old & LIVE == 0),
        ..Change::default()
    }
}

/// One live object fewer.
pub(crate) fn live_down(word: &AtomicU64) -> Change {
    let old = update(word, |old| {
        (old & LIVE != 0).then(|| clear_if_unused(old - 1))
    });
    let Some(old) = old else {
        return Change::default();
    };
    Change {
        last: old & LIVE == 1,
        free: (old - 1) & (LIVE | REFS) == 0,
        ..Change::default()
    }
}

/// Takes a reference for a read of a live object; false when the extent has no live object or
/// the references are at their maximum (they never carry into the owner).
pub(crate) fn get(word: &AtomicU64) -> bool {
    update(word, |old| {
        (old & LIVE != 0 && old & REFS != REFS).then(|| old + REF)
    })
    .is_some()
}

/// Takes a reference for a readback of `owner`: as [`get`], and false for another owner's
/// extent too, as the extent may have been given back and taken again since its word was read.
pub(crate) fn get_of(word: &AtomicU64, owner: u16) -> bool {
    update(word, |old| {
        let ours = (old >> OWNER_SHIFT) as u16 == owner;
        (ours && old & LIVE != 0 && old & REFS != REFS).then(|| old + REF)
    })
    .is_some()
}

/// Drops a reference.
pub(crate) fn put(word: &AtomicU64) -> Change {
    let old = update(word, |old| {
        (old & REFS != 0).then(|| clear_if_unused(old - REF))
    });
    Change {
        free: old.is_some_and(|old| (old - REF) & (LIVE | REFS) == 0),
        ..Change::default()
    }
}

/// The live objects, references and owner of a word as read.
#[cfg(test)]
pub(crate) fn fields(word: u64) -> (u64, u64, u16) {
    (
        word & LIVE,
        (word & REFS) >> REF_SHIFT,
        (word >> OWNER_SHIFT) as u16,
    )
}

/// A word with neither live objects nor references becomes zero.
fn clear_if_unused(word: u64) -> u64 {
    if word & (LIVE | REFS) == 0 {
        0
    } else {
        word
    }
}

/// Applies `f` to the word until the exchange holds; returns the old word, or `None` when `f`
/// refuses it.
fn update(word: &AtomicU64, f: impl Fn(u64) -> Option<u64>) -> Option<u64> {
    let mut old = word.load(Relaxed);
    loop {
        let new = f(old)?;
        match word.compare_exchange_weak(old, new, AcqRel, Relaxed) {
            Ok(_) => return Some(old),
            Err(now) => old = now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_round_trip() {
        let pos = position(7, 32767);
        assert_eq!((eid(pos), offset(pos)), (7, 32767));
        assert_eq!(untake(taken(1 << 30, 5)), (1 << 30, 5));
    }

    #[test]
    fn the_writer_reference_keeps_an_extent_whose_live_objects_went() {
        let word = AtomicU64::new(0);
        assert!(start(&word, 9));
        assert!(!start(&word, 9), "only a free extent starts");
        assert_eq!(live_up(&word).first, true);
        assert_eq!(live_up(&word), Change::default());
        assert_eq!(live_down(&word), Change::default());
        let last = live_down(&word);
        assert!(last.last && !last.free, "the writer still holds it");
        assert!(!get(&word), "no live object to read");
        assert_eq!(
            put(&word),
            Change {
                free: true,
                ..Change::default()
            }
        );
        assert_eq!(word.load(Relaxed), 0);
        // Nothing left to take off.
        assert_eq!(live_down(&word), Change::default());
        assert_eq!(put(&word), Change::default());
    }

    #[test]
    fn references_saturate_and_the_last_one_frees() {
        let word = AtomicU64::new(0);
        assert!(start(&word, 3));
        live_up(&word);
        put(&word);
        for _ in 0..LIVE {
            assert!(get(&word));
        }
        assert!(!get(&word), "saturated");
        assert!(!get_of(&word, 3), "saturated for a readback too");
        assert_eq!(fields(word.load(Relaxed)), (1, LIVE, 3));
        assert!(live_down(&word).last);
        for _ in 1..LIVE {
            assert!(!put(&word).free);
        }
        assert!(put(&word).free);
        assert_eq!(word.load(Relaxed), 0);
    }

    #[test]
    fn a_readback_reference_is_taken_only_on_a_live_extent_of_its_owner() {
        let word = AtomicU64::new(0);
        assert!(!get_of(&word, 0), "a free extent");
        assert!(start(&word, 3));
        assert!(!get_of(&word, 3), "no live object yet");
        live_up(&word);
        assert!(!get_of(&word, 4), "another owner's");
        assert!(get_of(&word, 3));
        assert_eq!(fields(word.load(Relaxed)), (1, 2, 3));
    }
}

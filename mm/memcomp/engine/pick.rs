// SPDX-License-Identifier: GPL-2.0-only

//! Picking cold objects of one owner to write back.
//!
//! Two passes over the slot table. The first adds up the bytes of the owner's pool objects by
//! age, in buckets of 1024 ticks; the second hands out the slots of the older buckets and, of
//! the youngest bucket needed, only what covers the rest of the bytes asked for. The passes
//! read meta words without locks: the writeback locks each slot and checks it again. Both let
//! other work run after each leaf.
//!
//! Ages are 16-bit ticks that wrap. The top bucket is taken as newer than the clock the pick
//! read: stores keep coming during the scan, and their ages are a tick or two ahead of it.

use super::meta::{
    Meta,
    State, //
};
use super::{
    Engine,
    Env, //
};

const BUCKETS: usize = 64;
const BUCKET_SHIFT: u32 = 10;

impl<E: Env> Engine<E> {
    /// Hands the slots of owner `id`'s oldest pool objects to `take` until they cover about
    /// `bytes`; returns the bytes handed out.
    ///
    /// The slots come in slot order, not oldest first, and `take` returning false stops the
    /// scan: a caller that can take less than `bytes` asks for less.
    pub(crate) fn pick(&self, id: u16, bytes: u64, mut take: impl FnMut(usize) -> bool) -> u64 {
        if bytes == 0 {
            return 0;
        }
        let now = self.env.now();
        let bucket = |meta: Meta| match (now.wrapping_sub(meta.age()) >> BUCKET_SHIFT) as usize {
            b if b == BUCKETS - 1 => 0,
            b => b,
        };
        let mut sizes = [0u64; BUCKETS];
        self.scan(id, |_, meta| {
            sizes[bucket(meta)] += meta.len() as u64;
            true
        });
        // The youngest bucket that, with the older ones, covers `bytes`.
        let mut cut = None;
        let mut older = 0;
        for (b, &size) in sizes.iter().enumerate().rev() {
            if older + size >= bytes {
                cut = Some(b);
                break;
            }
            older += size;
        }
        // Everything fits: the youngest bucket is the cut, with the rest of the bytes, which
        // bounds what stores during the scan add to it.
        let (cut, older) = match cut {
            Some(cut) => (cut, older),
            None => (0, older - sizes[0]),
        };
        // Bytes still to hand out from the older buckets and from the cut bucket.
        let mut from_older = older;
        let mut from_cut = bytes - older;
        let mut picked = 0;
        self.scan(id, |index, meta| {
            let b = bucket(meta);
            let len = meta.len() as u64;
            if b > cut && from_older > 0 {
                from_older = from_older.saturating_sub(len);
            } else if b >= cut && from_cut > 0 {
                from_cut = from_cut.saturating_sub(len);
            } else {
                return true;
            }
            picked += len;
            take(index) && (from_older > 0 || from_cut > 0)
        });
        picked
    }

    /// Calls `f` with each slot holding a pool object of owner `id`, and not held by a
    /// writeback, until it returns false.
    fn scan(&self, id: u16, mut f: impl FnMut(usize, Meta) -> bool) {
        self.slots.each_leaf(|first, leaf| {
            for (i, slot) in leaf.iter().enumerate() {
                let meta = slot.peek();
                let ours = meta.state() == State::Pool && !meta.busy() && meta.owner() == id;
                if ours && !f(first + i, meta) {
                    return false;
                }
            }
            self.env.resched();
            true
        });
    }
}

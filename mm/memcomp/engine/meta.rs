// SPDX-License-Identifier: GPL-2.0-only

//! The meta word of a slot: what the slot holds and three control bits.
//!
//! An all-zero word is an empty, unlocked slot, so a zeroed leaf is a valid leaf.

/// The largest page size the length field holds.
pub(crate) const PAGE_MAX: usize = (1 << LEN_BITS) - 1;

const STATE_BITS: u32 = 3;
const LEN_SHIFT: u32 = 5;
const LEN_BITS: u32 = 13;
const ALGO_SHIFT: u32 = LEN_SHIFT + LEN_BITS;
const ALGO_BITS: u32 = 4;
const OWNER_SHIFT: u32 = ALGO_SHIFT + ALGO_BITS;
const AGE_SHIFT: u32 = OWNER_SHIFT + 16;
const BUSY_SHIFT: u32 = AGE_SHIFT + 16;
// Bits above BUSY_SHIFT are free.

/// What a slot holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Nothing.
    Empty,
    /// A same-filled page; the handle is the fill word.
    Same,
    /// A zsmalloc object; the handle is its zsmalloc handle.
    Pool,
    /// A zsmalloc object that a writeback copied into an extent, under the slot lock, and is
    /// writing out. Reads still use the pool copy; a free frees the pool copy and leaves the
    /// extent's accounting to the writeback.
    ///
    /// The writeback takes only a pool slot that is not busy, checked under the lock, and sets
    /// [`Meta::BUSY`] with this state. The bit stays through every change of the slot until that
    /// writeback's completion clears it, and no writeback takes a busy slot, so only the
    /// writeback that set it can find the slot `Moving`. State and handle alone cannot tell:
    /// zsmalloc soon hands a freed handle out again.
    ///
    /// Every slot a writeback took gets exactly one completion, under the lock, also when the
    /// write failed or was never submitted. If the slot is still `Moving`, a written extent
    /// makes it [`State::Disk`] and a failed one makes it [`State::Pool`] again with the same
    /// handle; any other entry is a later one and stays. The completion clears the busy bit in
    /// every case, before the writeback leaves the gate.
    Moving,
    /// An object on the backing device; the handle is its position.
    Disk,
}

/// A meta word as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Meta(pub(crate) u64);

impl Meta {
    /// Set while a path changes the slot; taken only in process context.
    pub(crate) const LOCK: u64 = 1 << STATE_BITS;
    /// A free was asked for while the slot was locked: the holder does it before unlocking.
    pub(crate) const FREE: u64 = 1 << (STATE_BITS + 1);
    /// A writeback holds the slot (see [`State::Moving`]); only its completion clears this.
    pub(crate) const BUSY: u64 = 1 << BUSY_SHIFT;
    /// The control bits: every update of the entry keeps them.
    pub(crate) const CONTROL: u64 = Self::LOCK | Self::FREE | Self::BUSY;

    pub(crate) fn state(self) -> State {
        match self.0 & ((1 << STATE_BITS) - 1) {
            0 => State::Empty,
            1 => State::Same,
            2 => State::Pool,
            3 => State::Moving,
            // Only the values above are ever written.
            _ => State::Disk,
        }
    }

    pub(crate) fn locked(self) -> bool {
        self.0 & Self::LOCK != 0
    }

    pub(crate) fn freeing(self) -> bool {
        self.0 & Self::FREE != 0
    }

    pub(crate) fn len(self) -> usize {
        field(self.0, LEN_SHIFT, LEN_BITS) as usize
    }

    pub(crate) fn owner(self) -> u16 {
        field(self.0, OWNER_SHIFT, 16) as u16
    }

    pub(crate) fn age(self) -> u16 {
        field(self.0, AGE_SHIFT, 16) as u16
    }

    pub(crate) fn busy(self) -> bool {
        self.0 & Self::BUSY != 0
    }
}

/// What a slot holds, without the control bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) state: State,
    /// Fill word, zsmalloc handle or backing position, by `state`.
    pub(crate) handle: u64,
    /// Bytes of the object: 0 for a same-filled page, the page size for a raw one.
    pub(crate) len: usize,
    /// Compressor of the object, as the compression streams number them.
    pub(crate) algo: u8,
    pub(crate) owner: u16,
    /// Coarse store time, for picking cold objects.
    pub(crate) age: u16,
}

impl Entry {
    pub(crate) const EMPTY: Entry = Entry {
        state: State::Empty,
        handle: 0,
        len: 0,
        algo: 0,
        owner: 0,
        age: 0,
    };

    /// The entry bits of the meta word.
    pub(crate) fn pack(&self) -> u64 {
        let state = match self.state {
            State::Empty => 0,
            State::Same => 1,
            State::Pool => 2,
            State::Moving => 3,
            State::Disk => 4,
        };
        state
            | (self.len as u64 & mask(LEN_BITS)) << LEN_SHIFT
            | (self.algo as u64 & mask(ALGO_BITS)) << ALGO_SHIFT
            | (self.owner as u64) << OWNER_SHIFT
            | (self.age as u64) << AGE_SHIFT
    }

    pub(crate) fn unpack(meta: Meta, handle: u64) -> Entry {
        Entry {
            state: meta.state(),
            handle,
            len: meta.len(),
            algo: field(meta.0, ALGO_SHIFT, ALGO_BITS) as u8,
            owner: meta.owner(),
            age: meta.age(),
        }
    }
}

const fn mask(bits: u32) -> u64 {
    (1 << bits) - 1
}

fn field(word: u64, shift: u32, bits: u32) -> u64 {
    word >> shift & mask(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_an_empty_unlocked_slot() {
        let meta = Meta(0);
        assert_eq!(Entry::unpack(meta, 0), Entry::EMPTY);
        assert!(!meta.locked());
        assert!(!meta.freeing());
        assert_eq!(Entry::EMPTY.pack(), 0);
    }

    #[test]
    fn fields_round_trip_and_leave_the_control_bits() {
        let entry = Entry {
            state: State::Disk,
            handle: 7,
            len: PAGE_MAX,
            algo: 15,
            owner: u16::MAX,
            age: u16::MAX,
        };
        let packed = entry.pack();
        assert_eq!(packed & Meta::CONTROL, 0);
        assert_eq!(Entry::unpack(Meta(packed | Meta::CONTROL), 7), entry);
        const { assert!(PAGE_MAX >= 4096) };
        // The entry stays below the busy bit.
        assert!(packed < Meta::BUSY);
    }
}

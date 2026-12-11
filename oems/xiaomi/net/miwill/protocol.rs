// SPDX-License-Identifier: GPL-2.0-only

//! MiWiLL framing, management state, and redundant-packet suppression.

use core::sync::atomic::{
    AtomicU16,
    Ordering, //
};

pub(crate) const REDUNDANT: u8 = 1;
pub(crate) const PASS: u8 = 14;
pub(crate) const MANAGEMENT: u8 = 15;

pub(crate) enum Action {
    Drop,
    Decap,
    Deduplicate,
    Mode,
    Address([u8; 4]),
    Reset,
}

pub(crate) struct Redundancy {
    sequence: u16,
    shift: u64,
    buckets: [[u64; 1024]; 4],
}

impl Redundancy {
    pub(crate) const fn new() -> Self {
        Self {
            sequence: 0,
            shift: 0,
            buckets: [[0; 1024]; 4],
        }
    }

    pub(crate) fn reset(&mut self, tick: u64) {
        self.sequence = 0;
        self.shift = tick;
        for bucket in &mut self.buckets {
            bucket.fill(0);
        }
    }

    pub(crate) fn header(&mut self, encap: [u8; 2]) -> [u8; 8] {
        let seq = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        header(REDUNDANT, 0, seq, encap)
    }

    pub(crate) fn duplicate(&mut self, seq: u16, tick: u64) -> bool {
        let elapsed = tick.saturating_sub(self.shift);
        for step in 0..elapsed.min(4) {
            let old = (self.shift + step + 1) % 4;
            self.buckets[old as usize].fill(0);
        }
        self.shift = tick;
        let index = usize::from(seq / 64);
        let bit = 1 << (seq % 64);
        for bucket in &mut self.buckets {
            if bucket[index] & bit != 0 {
                bucket[index] &= !bit;
                return true;
            }
        }
        self.buckets[(tick % 4) as usize][index] |= bit;
        false
    }
}

static MANAGEMENT_SEQUENCE: AtomicU16 = AtomicU16::new(1);

pub(crate) fn action(bytes: &[u8], redundancy: bool) -> Action {
    if bytes.len() < 8 {
        return Action::Drop;
    }
    match bytes[0] & 15 {
        PASS => Action::Decap,
        MANAGEMENT => match bytes[1] {
            2 if bytes.len() >= 12 => Action::Address([bytes[8], bytes[9], bytes[10], bytes[11]]),
            3 => Action::Reset,
            _ => Action::Drop,
        },
        _ if redundancy => Action::Deduplicate,
        _ => Action::Mode,
    }
}

pub(crate) fn pass(mark: u32) -> bool {
    mark & 0x0ce0_0000 == 0x0800_0000
}

pub(crate) fn header(mode: u8, subtype: u8, seq: u16, encap: [u8; 2]) -> [u8; 8] {
    let sequence = seq.to_be_bytes();
    [
        0x10 | mode,
        subtype,
        sequence[0],
        sequence[1],
        0,
        0,
        encap[0],
        encap[1],
    ]
}

pub(crate) fn management_header(subtype: u8) -> [u8; 8] {
    let seq = MANAGEMENT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    header(MANAGEMENT, subtype, seq, [0xee, 0xe1])
}

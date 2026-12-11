// SPDX-License-Identifier: GPL-2.0-only

//! Admission of backing-device I/O and its stop for teardown.
//!
//! The stop bit and the count of I/O in flight are one atomic word. Were they two, an entering
//! path and the stopping path could each miss the other's store; with one word, every entry
//! after the stop sees the bit.
//!
//! Teardown: [`Gate::stop`], cancel and flush the engine's works (they enter through the gate
//! too, so flushing leaves none running), wait for [`Gate::idle`], then free the backing state.

use super::atomic::{
    AtomicU64,
    Ordering::{
        AcqRel,
        Acquire,
        Relaxed,
        Release, //
    }, //
};

const STOP: u64 = 1 << 63;

// One 64-bit word, as the module documentation says why; the interleaving tests cannot see a
// split into two words, and two 32-bit words would align to 4.
const _: () = assert!(core::mem::size_of::<Gate>() == 8 && core::mem::align_of::<Gate>() == 8);

/// The admission word.
pub(crate) struct Gate {
    word: AtomicU64,
}

impl Gate {
    pub(crate) const fn new() -> Gate {
        Gate {
            word: AtomicU64::new(0),
        }
    }

    /// Counts one I/O in, unless the gate is stopped.
    pub(crate) fn enter(&self) -> bool {
        let mut old = self.word.load(Relaxed);
        while old & STOP == 0 {
            match self
                .word
                .compare_exchange_weak(old, old + 1, Acquire, Relaxed)
            {
                Ok(_) => return true,
                Err(now) => old = now,
            }
        }
        false
    }

    /// Counts one I/O out; returns whether the gate is stopped and now idle, so the caller
    /// wakes the waiter.
    pub(crate) fn exit(&self) -> bool {
        self.word.fetch_sub(1, Release) == STOP | 1
    }

    /// Stops new entries; returns whether the gate is idle already.
    pub(crate) fn stop(&self) -> bool {
        self.word.fetch_or(STOP, AcqRel) & !STOP == 0
    }

    /// Whether the gate is stopped: a long call that holds an entry ends at its next step.
    pub(crate) fn stopped(&self) -> bool {
        self.word.load(Relaxed) & STOP != 0
    }

    /// Whether no I/O is in flight.
    pub(crate) fn idle(&self) -> bool {
        self.word.load(Acquire) & !STOP == 0
    }
}

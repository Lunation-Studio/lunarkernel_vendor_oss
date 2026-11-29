// SPDX-License-Identifier: GPL-2.0-only

//! Built-in forwarding modes and the redundancy state that every link shares.

use core::sync::atomic::{
    AtomicU64,
    AtomicU8,
    Ordering, //
};
use lunar::{
    prelude::*,
    sync::StaticSpin,
    time, //
};

use crate::protocol;

/// A forwarding mode selected through generic netlink.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Sends each frame on every port and drops duplicates on receive.
    Redundancy,
}

// Stock spells the redundant mode this way.
const NAMES: [(&[u8], Mode); 1] = [(b"redudancy".as_slice(), Mode::Redundancy)];

// Stock keeps one sequence counter and one duplicate window for all links.
static RED: StaticSpin<protocol::Redundancy> = StaticSpin::new(protocol::Redundancy::new());
static EPOCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn init() -> Result {
    RED.init(c_str!("red_lock"))
}

impl Mode {
    /// Looks a mode up by its netlink name.
    pub(crate) fn find(name: &[u8]) -> Option<Self> {
        NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, mode)| *mode)
    }

    fn name(self) -> &'static [u8] {
        NAMES
            .iter()
            .find(|(_, mode)| *mode == self)
            .map_or(&[] as &[u8], |(name, _)| *name)
    }

    /// Restarts the shared sequence and duplicate window, as on mode init and exit.
    pub(crate) fn reset(self) {
        match self {
            Self::Redundancy => {
                EPOCH.store(time::jiffies64(), Ordering::Relaxed);
                RED.with(|red| red.reset(0));
            }
        }
    }

    /// Returns the next header of a frame sent in this mode.
    pub(crate) fn header(self, encap: [u8; 2]) -> [u8; 8] {
        match self {
            Self::Redundancy => RED.with(|red| red.header(encap)),
        }
    }

    /// Reports whether a received sequence number at `tick` is a duplicate.
    pub(crate) fn duplicate(self, seq: u16, tick: u64) -> bool {
        match self {
            Self::Redundancy => RED.with(|red| red.duplicate(seq, tick)),
        }
    }
}

/// Jiffies since the last reset of the shared window.
pub(crate) fn elapsed() -> u64 {
    time::jiffies64().wrapping_sub(EPOCH.load(Ordering::Relaxed))
}

/// The active mode of a link, read by the data path without locks.
pub(crate) struct ModeCell(AtomicU8);

impl ModeCell {
    pub(crate) const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    pub(crate) fn get(&self) -> Option<Mode> {
        match self.0.load(Ordering::Acquire) {
            1 => Some(Mode::Redundancy),
            _ => None,
        }
    }

    fn set(&self, mode: Option<Mode>) {
        let value = match mode {
            Some(Mode::Redundancy) => 1,
            None => 0,
        };
        self.0.store(value, Ordering::Release);
    }

    /// Selects a mode by name. Configuration callers hold RTNL.
    ///
    /// The mode that is already active and an unknown name both fail with EINVAL, as in stock.
    pub(crate) fn select(&self, name: &[u8]) -> Result {
        if self.get().is_some_and(|old| old.name() == name) {
            return Err(EINVAL);
        }
        let mode = Mode::find(name).ok_or(EINVAL)?;
        // With a single mode, a link that reaches this point has none to clear, so the stock
        // busy check for links with ports cannot fire either.
        mode.reset();
        self.set(Some(mode));
        Ok(())
    }

    /// Clears the mode. `synchronize` waits for data path readers of the old mode.
    pub(crate) fn clear(&self, synchronize: impl FnOnce()) {
        let old = self.get();
        self.set(None);
        if let Some(old) = old {
            synchronize();
            old.reset();
        }
    }
}

// SPDX-License-Identifier: GPL-2.0-only
//! Where the nodes read their numbers: one function for each file.
//!
//! Each reads the engine of zram0 under the setup lock. Without an engine (zram0 not set up, or
//! set up without memcomp) they describe one that has not started: no bytes stored, no
//! compressor and every counter 0.

use core::fmt;
use core::fmt::Write;

use super::Snapshot;
use super::Stat;
use crate::ffi::{
    with_engine,
    PAGE, //
};

/// Returns the numbers of `stat`.
pub(crate) fn stat() -> Stat {
    with_engine(|engine| {
        let snap = engine.snapshot();
        Stat {
            logical: snap.pages * PAGE as u64,
            compressed: snap.compressed,
            pool: engine.env().pool_bytes(),
        }
    })
    .unwrap_or_default()
}

/// Writes the name of the compressor in use, without a newline.
pub(crate) fn compressor(out: &mut impl Write) -> fmt::Result {
    with_engine(|engine| engine.env().comp_name(out)).unwrap_or(Ok(()))
}

/// Returns the counters that `events` shows.
pub(crate) fn events() -> Snapshot {
    with_engine(|engine| engine.snapshot()).unwrap_or_default()
}

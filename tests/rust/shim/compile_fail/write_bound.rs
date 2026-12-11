// SPDX-License-Identifier: GPL-2.0
//! Negative compilation fixture for the shared shim API.

use lunar::error::Result;
use lunar::procfs::ProcFile;

struct TooLarge;

impl ProcFile for TooLarge {
    const WRITE_MAX: usize = 257;
}

static DATA: TooLarge = TooLarge;

/// Must fail during monomorphization: the proc write stack buffer is bounded.
pub fn write_bound() -> Result {
    PROC_NODES.register().map(drop)
}

lunar::proc! {
    PROC_NODES {
        dir: negative_write_bound,
        file {
            file: TooLarge,
            data: &DATA,
        },
    },
}

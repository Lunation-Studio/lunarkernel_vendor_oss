// SPDX-License-Identifier: GPL-2.0
//! Negative compilation fixture for the shared shim API.

use kernel::{
    c_str,
    error::Result, //
};
use lunar::procfs::{
    Dir,
    ProcFile, //
};

struct TooLarge;

impl ProcFile for TooLarge {
    const WRITE_MAX: usize = 257;
}

static DATA: TooLarge = TooLarge;

/// Must fail during monomorphization: the proc write stack buffer is bounded.
pub fn write_bound() -> Result {
    let mut dir = Dir::new(c_str!("negative_write_bound"))?;
    dir.add_file(c_str!("file"), 0o644, &DATA)
}

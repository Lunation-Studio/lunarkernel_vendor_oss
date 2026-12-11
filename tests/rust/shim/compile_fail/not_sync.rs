// SPDX-License-Identifier: GPL-2.0
//! Negative compilation fixture for the shared shim API.

use core::cell::Cell;
use lunar::procfs::ProcFile;

struct NotSync(Cell<u32>);

// Must fail: callbacks can run on several CPUs, so ProcFile requires Sync.
impl ProcFile for NotSync {}

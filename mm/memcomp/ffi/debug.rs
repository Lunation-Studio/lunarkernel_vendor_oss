// SPDX-License-Identifier: GPL-2.0-only

//! The debugfs files of the engine's test gates (`debug.rs`): memcomp is built in, so they are
//! the kernel's own `u32` files over the delays, which stay for good.

use lunar::debugfs::ResidentDir;
use lunar::Perm;

use crate::debug::{
    DONE_MS,
    PACK_MS, //
};

/// Creates `/sys/kernel/debug/memcomp/` and its files, for good.
pub(crate) fn register() {
    let dir = ResidentDir::new(c"memcomp", None);
    // SAFETY: the statics are aligned u32 storage that lives for good. The files read and
    // write them with plain scalar accesses while the engine loads them atomically (relaxed):
    // on arm64 an aligned 32-bit store is single-copy atomic, as for kernel READ_ONCE()
    // readers of debugfs u32 knobs, so a load sees the old or the new value. Debug builds
    // only (the option is off by default and never in a product), and the value is only a
    // delay.
    unsafe {
        dir.create_u32(c"pack_delay_ms", Perm::ROOT_ONLY, PACK_MS.as_ptr());
        dir.create_u32(c"done_delay_ms", Perm::ROOT_ONLY, DONE_MS.as_ptr());
    }
}

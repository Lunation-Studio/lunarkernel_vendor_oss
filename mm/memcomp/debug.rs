// SPDX-License-Identifier: GPL-2.0-only

//! Test gates of the engine, only with `CONFIG_LUNAR_MM_MEMCOMP_DEBUG` (never in a product
//! build): two debugfs `u32` files that hold a delay in milliseconds, 0 (off, the default) to
//! 10000; a larger value acts as 10000.
//!
//! - `/sys/kernel/debug/memcomp/pack_delay_ms`: a writeback sleeps this long after the objects of
//!   an extent are marked as moving and before the extent is sent, in process context, inside the
//!   engine's gate, with no slot lock and no stream held.
//! - `/sys/kernel/debug/memcomp/done_delay_ms`: the end of an extent write sleeps this long on
//!   the lunar write workqueue before the engine completes the write's slots.
//!
//! They widen the windows of a free during a write, of a reset with writes in flight and of a
//! fault read against a completion, so a test can hit them on purpose. memcomp is built in, so
//! the files are the kernel's own `u32` files, which stay for good and cannot refuse a value.

use core::sync::atomic::{
    AtomicU32,
    Ordering::Relaxed, //
};

use lunar::time::delay::fsleep;
use lunar::time::Delta;

/// The longest delay, in milliseconds.
const MAX_MS: u32 = 10_000;

/// `pack_delay_ms`, which `ffi/debug.rs` shows in debugfs.
pub(crate) static PACK_MS: AtomicU32 = AtomicU32::new(0);

/// `done_delay_ms`, which `ffi/debug.rs` shows in debugfs.
pub(crate) static DONE_MS: AtomicU32 = AtomicU32::new(0);

/// Sleeps `pack_delay_ms`. Process context.
pub(crate) fn pack_delay() {
    sleep(&PACK_MS);
}

/// Sleeps `done_delay_ms`. Process context.
pub(crate) fn done_delay() {
    sleep(&DONE_MS);
}

fn sleep(ms: &AtomicU32) {
    let ms = ms.load(Relaxed).min(MAX_MS);
    if ms != 0 {
        fsleep(Delta::from_millis(i64::from(ms)));
    }
}

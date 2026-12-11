// SPDX-License-Identifier: GPL-2.0

//! The printk rate limit of `pr_info_ratelimited()` and the other `_ratelimited` macros.

use crate::bindings;
use core::ffi::CStr;
use kernel::types::Opaque;

/// A rate limit for log messages, as C's `DEFINE_RATELIMIT_STATE(name,
/// DEFAULT_RATELIMIT_INTERVAL, DEFAULT_RATELIMIT_BURST)`: at most 10 messages in 5 seconds.
///
/// Declare one per message, as a static; [`allow`](Self::allow) is C `__ratelimit()`:
///
/// ```ignore
/// static READ: Ratelimit = Ratelimit::new(c"read");
///
/// // C: pr_info_ratelimited("read %s\n", name); in a function show()
/// if READ.allow(c"show") {
///     pr_info!("read {name}\n");
/// }
/// ```
pub struct Ratelimit(Opaque<bindings::ratelimit_state>);

// SAFETY: ___ratelimit() serializes every access to the state with its raw spinlock.
unsafe impl Sync for Ratelimit {}

impl Ratelimit {
    /// A fresh limit; `name` names its lock for lockdep. Only for a `static`: the lock has no
    /// lockdep key, which lockdep accepts for static storage only (elsewhere it turns itself
    /// off at the first `allow()`).
    pub const fn new(name: &'static CStr) -> Self {
        Self(Opaque::new(bindings::ratelimit_state {
            lock: crate::raw_spin::unlocked(name),
            interval: bindings::DEFAULT_RATELIMIT_INTERVAL as i32,
            burst: bindings::DEFAULT_RATELIMIT_BURST as i32,
            // SAFETY: the counters, the flags and the start time are integers, zero in
            // RATELIMIT_STATE_INIT() too.
            ..unsafe { core::mem::zeroed() }
        }))
    }

    /// Whether a message may be printed now (C `__ratelimit()`, `func` standing for its
    /// `__func__`). Once an interval with refused messages has passed, the next call prints
    /// `<func>: <n> callbacks suppressed` first. Any context but NMI.
    pub fn allow(&self, func: &CStr) -> bool {
        // SAFETY: the state is initialized and stays at its address while borrowed; func is a
        // terminated string that the call only prints.
        unsafe { bindings::___ratelimit(self.0.get(), func.as_ptr().cast()) != 0 }
    }
}

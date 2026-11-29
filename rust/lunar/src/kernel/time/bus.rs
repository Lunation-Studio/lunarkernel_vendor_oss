// SPDX-License-Identifier: GPL-2.0

//! Delay and wrapping tick helpers for bus driver timing.

use crate::bindings;

/// Delays using a busy wait below 10 us, a microsecond sleep below 20 ms, and msleep thereafter.
/// The latter rounds down to whole milliseconds. Call in process context.
pub fn delay_micros(micros: u32) {
    // SAFETY: the busy-wait argument is bounded and the sleeping arguments are ordered.
    unsafe {
        match micros {
            0..10 => bindings::__udelay(micros as _),
            10..20_000 => bindings::usleep_range_state(
                micros as _,
                (micros + 1) as _,
                bindings::TASK_UNINTERRUPTIBLE,
            ),
            _ => bindings::msleep(micros / 1000),
        }
    }
}

/// Returns the native jiffies clock converted to milliseconds and truncated to 32 bits.
pub fn tick_millis() -> u32 {
    // SAFETY: this helper only reads the native tick counter.
    unsafe { bindings::lunar_rust_helper_tick_millis() }
}

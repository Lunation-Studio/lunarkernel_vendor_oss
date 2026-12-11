// SPDX-License-Identifier: GPL-2.0
// Ported from ACK android17-6.18-2026-06_r75 (ca332eba048a) rust/kernel/time/delay.rs.
// Changes: Use lunar bindings and kernel ffi types; sleep_ms() and sleep_interruptible_us() are
// lunar's own; ignore examples.

//! Delay and sleep primitives.
//!
//! This module contains the kernel APIs related to delay and sleep that
//! have been ported or wrapped for usage by Rust code in the kernel.
//!
//! C header: [`include/linux/delay.h`](srctree/include/linux/delay.h).

use super::Delta;
use crate::bindings;
use crate::ffi::c_ulong;

/// Sleeps for a given duration at least.
///
/// Equivalent to the C side [`fsleep()`], flexible sleep function,
/// which automatically chooses the best sleep method based on a duration.
///
/// `delta` must be within `[0, i32::MAX]` microseconds;
/// otherwise, it is erroneous behavior. That is, it is considered a bug
/// to call this function with an out-of-range value, in which case the function
/// will sleep for at least the maximum value in the range and may warn
/// in the future.
///
/// The behavior above differs from the C side [`fsleep()`] for which out-of-range
/// values mean "infinite timeout" instead.
///
/// This function can only be used in a nonatomic context.
///
/// [`fsleep()`]: https://docs.kernel.org/timers/delay_sleep_functions.html#c.fsleep
pub fn fsleep(delta: Delta) {
    // The maximum value is set to `i32::MAX` microseconds to prevent integer
    // overflow inside fsleep, which could lead to unintentional infinite sleep.
    const MAX_DELTA: Delta = Delta::from_micros(i32::MAX as i64);

    let delta = if (Delta::ZERO..=MAX_DELTA).contains(&delta) {
        delta
    } else {
        // TODO: Add WARN_ONCE() when it's supported.
        MAX_DELTA
    };

    // SAFETY: It is always safe to call `fsleep()` with any duration.
    unsafe {
        // Convert the duration to microseconds and round up to preserve
        // the guarantee; `fsleep()` sleeps for at least the provided duration,
        // but that it may sleep for longer under some circumstances.
        bindings::fsleep(delta.as_micros_ceil() as c_ulong)
    }
}

/// Sleeps in process context using the kernel's uninterruptible millisecond sleep.
#[inline]
pub fn sleep_ms(milliseconds: u32) {
    // SAFETY: The caller uses process context and msleep accepts an unsigned millisecond count.
    unsafe { bindings::msleep(milliseconds) };
}

/// Sleeps in process context with no slack and with `TASK_INTERRUPTIBLE` state.
#[inline]
pub fn sleep_interruptible_us(microseconds: c_ulong) {
    // SAFETY: Equal bounds are permitted and TASK_INTERRUPTIBLE is a valid sleep state.
    unsafe {
        bindings::usleep_range_state(
            microseconds,
            microseconds,
            kernel::bindings::TASK_INTERRUPTIBLE,
        )
    };
}

// SPDX-License-Identifier: GPL-2.0

//! Kernel log messages with an explicit level and no module-name prefix.

use crate::bindings;
use core::fmt;
use kernel::{
    c_str,
    str::CStr, //
};

/// The kernel's single-byte log levels.
pub enum Level {
    /// System is unusable (0).
    Emerg,
    /// Immediate action required (1).
    Alert,
    /// Critical condition (2).
    Crit,
    /// Error (3).
    Err,
    /// Warning (4).
    Warn,
    /// Notice (5).
    Notice,
    /// Informational message (6).
    Info,
    /// Debug message (7).
    Debug,
}

/// Prints exactly the formatted text after the selected `\x01<level>` prefix.
///
/// No module name or newline is added. Formatting must obey the caller's context
/// restrictions; in particular, a `Display` implementation must not sleep in a hook.
pub fn raw(level: Level, args: fmt::Arguments<'_>) {
    let format = match level {
        Level::Emerg => c_str!("\x010%pA"),
        Level::Alert => c_str!("\x011%pA"),
        Level::Crit => c_str!("\x012%pA"),
        Level::Err => c_str!("\x013%pA"),
        Level::Warn => c_str!("\x014%pA"),
        Level::Notice => c_str!("\x015%pA"),
        Level::Info => c_str!("\x016%pA"),
        Level::Debug => c_str!("\x017%pA"),
    };
    // SAFETY: every format is a fixed terminated string containing one %pA;
    // the arguments remain live until printk's synchronous formatting returns.
    unsafe { bindings::_printk(format.as_char_ptr(), &args as *const fmt::Arguments<'_>) };
}

/// Prints without a module prefix, as in `lunar::pr_raw!(err, "invalid value {}\n", value)`.
#[macro_export]
macro_rules! pr_raw {
    (emerg, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Emerg, format_args!($($arg)*)) };
    (alert, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Alert, format_args!($($arg)*)) };
    (crit, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Crit, format_args!($($arg)*)) };
    (err, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Err, format_args!($($arg)*)) };
    (warn, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Warn, format_args!($($arg)*)) };
    (notice, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Notice, format_args!($($arg)*)) };
    (info, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Info, format_args!($($arg)*)) };
    (debug, $($arg:tt)*) => { $crate::log::raw($crate::log::Level::Debug, format_args!($($arg)*)) };
}

/// Stock callback-registration error, preserving printk's hashed %p representation.
pub fn perf_invalid_callback(command: u32, address: *mut crate::ffi::c_void) {
    // SAFETY: fixed format consumes exactly an int and a non-dereferenced pointer value.
    unsafe {
        bindings::_printk(
            kernel::c_str!("\x013perf_actuator: invalid cmd:%d or func:%p\n").as_char_ptr(),
            command as i32,
            address,
        )
    };
}

/// Stops the system with C's `panic("%s", message)`.
///
/// Unlike a Rust `panic!`, which is a kernel BUG, this runs the panic notifiers, prints
/// `Kernel panic - not syncing: <message>` and then reboots or halts as `panic=` configures.
/// It never returns. Any context.
///
/// ```ignore
/// // C: panic("Panic trigger come from SYS_RESTART\n");
/// lunar::log::panic(c_str!("Panic trigger come from SYS_RESTART\n"));
/// ```
pub fn panic(message: &CStr) -> ! {
    // SAFETY: the fixed format consumes exactly one terminated string, which stays live because
    // panic() never returns.
    unsafe { bindings::panic(c_str!("%s").as_char_ptr(), message.as_char_ptr()) }
}

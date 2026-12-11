// SPDX-License-Identifier: GPL-2.0

//! Kernel log messages: `pr_err!` and the other levels, with the module's log prefix.

use crate::bindings;
use core::ffi::CStr;
use core::fmt;

crate::branch! {
    android16_6_12 => {}
    android17_6_18 => {
        #[path = "log/ratelimit.rs"]
        mod ratelimit;

        pub use ratelimit::Ratelimit;
    }
}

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
#[doc(hidden)]
///
/// No module name or newline is added. Formatting must obey the caller's context
/// restrictions; in particular, a `Display` implementation must not sleep in a hook.
pub fn raw(level: Level, args: fmt::Arguments<'_>) {
    let format = match level {
        Level::Emerg => c"\x010%pA",
        Level::Alert => c"\x011%pA",
        Level::Crit => c"\x012%pA",
        Level::Err => c"\x013%pA",
        Level::Warn => c"\x014%pA",
        Level::Notice => c"\x015%pA",
        Level::Info => c"\x016%pA",
        Level::Debug => c"\x017%pA",
    };
    // SAFETY: every format is a fixed terminated string containing one %pA;
    // the arguments remain live until printk's synchronous formatting returns.
    unsafe { bindings::_printk(format.as_ptr().cast(), &args as *const fmt::Arguments<'_>) };
}

/// The log prefix `module!` gives by default: the module name, from `__LOG_PREFIX` (the name
/// with a NUL).
#[doc(hidden)]
pub const fn __module_prefix(name: &'static [u8]) -> Option<&'static CStr> {
    match CStr::from_bytes_with_nul(name) {
        Ok(prefix) => Some(prefix),
        Err(_) => panic!("a module name ends with its only NUL"),
    }
}

/// Prints with the level's fixed format and the module's log prefix.
///
/// The invoking crate root defines `__PR_PREFIX`, as `lunar::module!` does: the prefix
/// (`<prefix>: <message>`), or `None` for messages without one.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
#[expect(
    clippy::crate_in_macro_def,
    reason = "`crate::__PR_PREFIX` names the prefix of the invoking crate, not of lunar"
)]
macro_rules! __pr {
    ($level:ident, $format:ident, $($arg:tt)*) => {
        // `format_args!` borrows temporaries that a `match` scrutinee keeps alive.
        match format_args!($($arg)*) {
            args => match crate::__PR_PREFIX {
                ::core::option::Option::Some(prefix) => {
                    // SAFETY: the format is the kernel's fixed one for the level, with one %s
                    // for the prefix, a C string and so terminated.
                    unsafe {
                        ::kernel::print::call_printk(
                            &::kernel::print::format_strings::$format,
                            ::core::ffi::CStr::to_bytes_with_nul(prefix),
                            args,
                        )
                    }
                }
                ::core::option::Option::None => {
                    $crate::log::raw($crate::log::Level::$level, args)
                }
            },
        }
    };
}

/// Prints an emergency message (level 0): the system is unusable.
#[macro_export]
macro_rules! pr_emerg {
    ($($arg:tt)*) => { $crate::__pr!(Emerg, EMERG, $($arg)*) };
}

/// Prints an alert (level 1): action must be taken immediately.
#[macro_export]
macro_rules! pr_alert {
    ($($arg:tt)*) => { $crate::__pr!(Alert, ALERT, $($arg)*) };
}

/// Prints a critical message (level 2).
#[macro_export]
macro_rules! pr_crit {
    ($($arg:tt)*) => { $crate::__pr!(Crit, CRIT, $($arg)*) };
}

/// Prints an error (level 3).
///
/// The module's log prefix comes first (`module!`'s `log_prefix`, by default the module name):
/// `pr_err!("bad value {}\n", value)` prints `<prefix>: bad value 3`.
#[macro_export]
macro_rules! pr_err {
    ($($arg:tt)*) => { $crate::__pr!(Err, ERR, $($arg)*) };
}

/// Prints a warning (level 4).
#[macro_export]
macro_rules! pr_warn {
    ($($arg:tt)*) => { $crate::__pr!(Warn, WARNING, $($arg)*) };
}

/// Prints a notice (level 5).
#[macro_export]
macro_rules! pr_notice {
    ($($arg:tt)*) => { $crate::__pr!(Notice, NOTICE, $($arg)*) };
}

/// Prints an informational message (level 6).
#[macro_export]
macro_rules! pr_info {
    ($($arg:tt)*) => { $crate::__pr!(Info, INFO, $($arg)*) };
}

/// Prints a debug message (level 7), only in a kernel built with Rust debug assertions.
#[macro_export]
macro_rules! pr_debug {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            $crate::__pr!(Debug, DEBUG, $($arg)*)
        }
    };
}

/// Continues the previous message, without a level or a prefix.
#[macro_export]
macro_rules! pr_cont {
    ($($arg:tt)*) => { ::kernel::print::call_printk_cont(format_args!($($arg)*)) };
}

/// Stock callback-registration error, preserving printk's hashed %p representation.
pub fn perf_invalid_callback(command: u32, address: *mut crate::ffi::c_void) {
    // SAFETY: fixed format consumes exactly an int and a non-dereferenced pointer value.
    unsafe {
        bindings::_printk(
            c"\x013perf_actuator: invalid cmd:%d or func:%p\n"
                .as_ptr()
                .cast(),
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
/// lunar::log::panic(c"Panic trigger come from SYS_RESTART\n");
/// ```
pub fn panic(message: &CStr) -> ! {
    // SAFETY: the fixed format consumes exactly one terminated string, which stays live because
    // panic() never returns.
    unsafe {
        bindings::panic(
            c"%s".as_ptr().cast(),
            message.as_ptr().cast::<crate::ffi::c_char>(),
        )
    }
}

// SPDX-License-Identifier: GPL-2.0

//! The `lunar` prelude: what almost every module uses, the same on 6.12 and 6.18.
//!
//! ```ignore
//! use lunar::prelude::*;
//! ```
//!
//! The list is written out item by item instead of re-exporting the kernel crate's prelude,
//! which gains and loses names between kernel versions; a new kernel version therefore never
//! changes what a module sees through this prelude. The errno constants of
//! [`error::code`](crate::error::code) are the one glob, because they follow the C header.

#[doc(no_inline)]
pub use core::{
    format_args as fmt,
    mem::{
        align_of,
        align_of_val,
        size_of,
        size_of_val, //
    },
    pin::Pin, //
};

pub use crate::{
    alloc::{
        flags::{
            __GFP_HIGHMEM,
            __GFP_NOWARN,
            __GFP_ZERO,
            GFP_ATOMIC,
            GFP_KERNEL,
            GFP_KERNEL_ACCOUNT,
            GFP_NOWAIT, //
        },
        Box,
        KBox,
        KVBox,
        KVVec,
        KVec,
        VBox,
        VVec,
        Vec, //
    },
    error::{
        code::*,
        Error,
        Result, //
    },
    ffi::{
        c_char,
        c_int,
        c_long,
        c_longlong,
        c_schar,
        c_short,
        c_uchar,
        c_uint,
        c_ulong,
        c_ulonglong,
        c_ushort,
        c_void, //
    },
    sync::Completion,
    Module,
    ThisModule, //
};

pub use crate::{
    c_str,
    dev_alert,
    dev_crit,
    dev_dbg,
    dev_emerg,
    dev_err,
    dev_info,
    dev_notice,
    dev_warn,
    module, //
};

pub use kernel::prelude::{
    build_assert,
    dbg,
    init,
    pin_data,
    pin_init,
    pinned_drop,
    pr_alert,
    pr_crit,
    pr_debug,
    pr_emerg,
    pr_err,
    pr_info,
    pr_notice,
    pr_warn,
    static_assert,
    try_init,
    try_pin_init,
    vtable,
    InPlaceInit,
    InPlaceWrite,
    Init,
    PinInit,
    Zeroable, //
};

// Kept from the kernel prelude until lunar interfaces take `core::ffi::CStr` and the current task
// comes from `lunar::task::current()` everywhere; new code uses `c"..."` literals and
// `lunar::task::current()`.
pub use kernel::prelude::{
    current,
    CStr, //
};

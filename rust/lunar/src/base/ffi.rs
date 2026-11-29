// SPDX-License-Identifier: GPL-2.0

//! The C integer types, as the kernel defines them (`c_long` is 64 bits on arm64).
//!
//! The same items on 6.12 and 6.18; they are also in [`lunar::prelude`](crate::prelude).

pub use kernel::ffi::{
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
};

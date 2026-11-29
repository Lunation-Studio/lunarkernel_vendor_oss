// SPDX-License-Identifier: GPL-2.0

//! Kernel allocations: owned boxes and vectors and the allocation [`flags`].
//!
//! The same items on 6.12 and 6.18.

pub use kernel::alloc::{
    flags,
    AllocError,
    Box,
    Flags,
    KBox,
    KVBox,
    KVVec,
    KVec,
    VBox,
    VVec,
    Vec, //
};

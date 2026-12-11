// SPDX-License-Identifier: GPL-2.0-only

//! The atomics of the words that the engine's protocols run on.
//!
//! The kernel build uses the core atomics. The host tests swap in model atomics that let a
//! scheduler interleave the threads of a test at every operation; counters stay core atomics.

pub(crate) use core::sync::atomic::Ordering;
#[cfg(not(test))]
pub(crate) use core::sync::atomic::{
    AtomicU32,
    AtomicU64, //
};

#[cfg(test)]
pub(crate) use super::tests::model::{
    AtomicU32,
    AtomicU64, //
};

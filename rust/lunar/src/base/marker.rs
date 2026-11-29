// SPDX-License-Identifier: GPL-2.0

//! Marker types.

/// Zero-sized marker that makes a type neither `Send` nor `Sync`.
///
/// Use it as a field to tie a guard to the CPU or the task that created it; construct it with
/// the constant of the same name: `NotThreadSafe`.
pub use kernel::types::NotThreadSafe;

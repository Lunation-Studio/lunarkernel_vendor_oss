// SPDX-License-Identifier: GPL-2.0

//! The `lunar_core` crate: Rust facades of the lunar core features (`core/*` in the vendor tree).
//!
//! The lunar core is a set of built-in C features that collect and publish shared facts: the
//! extension areas ([`ext`]), counter files ([`stats`]), system state ([`state`]), task context
//! ([`ctx`]) and boost accounting ([`boost`]). Their functions are not exported, so a Rust module
//! reaches them only through these facades, which are built into vmlinux next to the `lunar`
//! crate (vendor feature `rust/lunar`, built by the same `rust/Makefile` patch).
//!
//! A facade is a stateless safe wrapper that follows the C interface one to one: each item
//! converts types, checks what the C side requires, and calls the matching C function or does
//! what the matching inline helper of the C header does. Mechanism and state, such as which
//! source holds a hint or how boosts are counted, stay in the C feature, so that C and Rust
//! callers share them.
//! A facade builds only when its feature is selected (`CONFIG_LUNAR_CORE_*`).
//!
//! Every Rust feature links the crate: `use lunar_core::{ctx, stats};`,
//! `lunar_core::task_ext! { .. }`, `lunar_core::counters! { .. }`.

#![no_std]
#![feature(allow_internal_unsafe)]
#![expect(
    internal_features,
    reason = "the lunar_core macros need allow_internal_unsafe"
)]
#![warn(clippy::undocumented_unsafe_blocks)]

// Ensure conditional compilation based on the kernel configuration works.
#[cfg(not(CONFIG_LUNAR_RUST_LUNAR))]
compile_error!("Missing kernel configuration for conditional compilation");

#[cfg(CONFIG_LUNAR_CORE_BOOST)]
pub mod boost;
#[cfg(CONFIG_LUNAR_CORE_CTX)]
pub mod ctx;
#[cfg(CONFIG_LUNAR_CORE_EXT)]
pub mod ext;
#[cfg(CONFIG_LUNAR_CORE_STATE)]
pub mod state;
#[cfg(CONFIG_LUNAR_CORE_STATS)]
pub mod stats;

#[cfg(CONFIG_LUNAR_CORE_EXT)]
#[doc(inline)]
pub use crate::__lunar_rq_ext as rq_ext;
#[cfg(CONFIG_LUNAR_CORE_EXT)]
#[doc(inline)]
pub use crate::__lunar_signal_ext as signal_ext;
#[cfg(CONFIG_LUNAR_CORE_EXT)]
#[doc(inline)]
pub use crate::__lunar_task_ext as task_ext;

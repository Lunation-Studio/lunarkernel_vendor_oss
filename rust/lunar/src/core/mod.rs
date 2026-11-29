// SPDX-License-Identifier: GPL-2.0

//! Facades of the lunar core features (`core/*` in the vendor tree).
//!
//! The lunar core is a set of built-in C features that collect and publish shared facts: the
//! extension areas ([`ext`]), counter files ([`stats`]), system state ([`state`]), task context
//! ([`ctx`]) and boost accounting ([`boost`]). Their functions are not exported, so a Rust module
//! reaches them only through these facades, which are built into the crate.
//!
//! A facade is a stateless safe wrapper that follows the C interface one to one: each item
//! converts types, checks what the C side requires, and calls the matching C function or does
//! what the matching inline helper of the C header does. Mechanism and state, such as which
//! source holds a hint or how boosts are counted, stay in the C feature, so that C and Rust
//! callers share them.
//! A facade builds only when its feature is selected (`CONFIG_LUNAR_CORE_*`).
//!
//! Import the facades, not this module: `use lunar::core::{ctx, stats};`. A module named `core`
//! in scope would hide Rust's own `core` crate, so every `core::` path there stops compiling.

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

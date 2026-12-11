// SPDX-License-Identifier: GPL-2.0-only

/// Declares C ABI imports from a feature or a stock module. Calling an
/// imported function or accessing imported storage still requires `unsafe`.
///
/// Start with `from: "feature/id",` for a feature or `stock: "module",` for a
/// stock module; the foreign items with their attributes follow:
///
/// ```ignore
/// lunar::import! {
///     from: "misc/demo",
///     #[link_name = "demo_set_prio"]
///     fn c_demo_set_prio(p: *mut bindings::task_struct, prio: i32) -> i32;
/// }
/// ```
///
/// What the build tool checks depends on the form:
///
/// - A function that the provider exports with `#[lunar::export]`: the provider
///   and the signature, compared as spelled after normalizing scalar aliases.
///   A type named the same in both crates is taken as the same C type.
/// - Any other function or storage of a feature: the provider and the kind
///   (function or data) only, not its type or mutability.
/// - A stock import: only that no feature loaded with this one exports the
///   name.
///
/// Check what the tool does not against the C declaration or the Rust item
/// that defines the symbol.
#[macro_export]
macro_rules! import {
    (from: $provider:literal, $($items:tt)*) => {
        #[allow(improper_ctypes, reason = "features can pass opaque kernel objects by pointer")]
        extern "C" { $($items)* }
    };
    (stock: $provider:literal, $($items:tt)*) => {
        $crate::import! { from: $provider, $($items)* }
    };
}

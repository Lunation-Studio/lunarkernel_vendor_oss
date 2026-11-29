// SPDX-License-Identifier: GPL-2.0

//! C-ABI exports whose public symbols, CRCs and namespaces are defined by C wrappers.
//!
//! Pair [`export!`](crate::export!) with `LUNAR_RUST_EXPORT[_GPL][_AS]` in the same module.
//! The build checks each wrapper's DWARF signature against the Rust bridge before stripping.
//! To preserve an existing CRC, include the original C declarations and use the exact original
//! prototype, typedefs, export kind and namespace.

/// Defines a C-ABI bridge, with an optional independent `as id` for builtin coexistence.
/// Use `fn name(args) -> Result => handler;` to keep the body in an ordinary Rust function.
/// Native handlers are safe; legacy C bridges also accept unsafe Rust handlers whose
/// preconditions are satisfied by the C caller. Exact function-pointer types are checked.
///
/// Raw-pointer preconditions belong on the supplied function and its C caller. Use `unsafe fn`
/// when its body relies on caller guarantees. Public function docs are preserved by the macro.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! export {
    // Keep legacy bridges distinct from handlers so signature DWARF survives LLVM folding.
    // A safe declaration takes only a safe handler; `unsafe fn` declarations below opt in.
    ($(#[$meta:meta])* $vis:vis fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::export! { $(#[$meta])* #[inline(never)] $vis fn $name as $id ($($arg: $ty),*) $(-> $ret)? {
            const _: fn($($ty),*) $(-> $ret)? = $handler;
            $handler($($arg),*)
        } }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::export! { $(#[$meta])* #[inline(never)] $vis fn $name as $name ($($arg: $ty),*) $(-> $ret)? {
            const _: fn($($ty),*) $(-> $ret)? = $handler;
            $handler($($arg),*)
        } }
    };
    ($(#[$meta:meta])* $vis:vis unsafe fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::export! { $(#[$meta])* #[inline(never)] $vis unsafe fn $name as $id ($($arg: $ty),*) $(-> $ret)? {
            const _: unsafe fn($($ty),*) $(-> $ret)? = $handler;
            // SAFETY: the C caller satisfies the declared bridge's existing contract.
            unsafe { $handler($($arg),*) }
        } }
    };
    ($(#[$meta:meta])* $vis:vis unsafe fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::export! { $(#[$meta])* #[inline(never)] $vis unsafe fn $name as $name ($($arg: $ty),*) $(-> $ret)? {
            const _: unsafe fn($($ty),*) $(-> $ret)? = $handler;
            // SAFETY: the C caller satisfies the declared bridge's existing contract.
            unsafe { $handler($($arg),*) }
        } }
    };
    ($(#[$flag:ident $(= $value:literal)?])* c: $c:literal, $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta [""] [""] [""] [] [$(#[$flag $(= $value)?])*] $c; $($rest)* }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::export! { @define [] [$(#[$meta])*] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? $body }
    };
    ($(#[$meta:meta])* $vis:vis unsafe fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::export! { @define [unsafe] [$(#[$meta])*] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? $body }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::export! { $(#[$meta])* $vis fn $name as $name($($arg: $ty),*) $(-> $ret)? $body }
    };
    ($(#[$meta:meta])* $vis:vis unsafe fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::export! { $(#[$meta])* $vis unsafe fn $name as $name($($arg: $ty),*) $(-> $ret)? $body }
    };
    (@define [$($safety:tt)*] [$($meta:tt)*] [$vis:vis] $name:ident as $id:ident ($($arg:ident: $ty:ty),*) $(-> $ret:ty)? $body:block) => {
        const _: () = {
            $($meta)*
            #[export_name = concat!("lunar_rust_export_", stringify!($id))]
            $vis $($safety)* extern "C" fn $name($($arg: $ty),*) $(-> $ret)? $body
        };
    };
}

/// Declares READ_ONCE/WRITE_ONCE access to a variable defined and exported by the C half.
///
/// The optional `as id` pairs with `LUNAR_RUST_EXPORT_VAR[_GPL]_AS`. Scalar types are the same
/// sealed set as [`module_param!`](crate::module_param!). This creates no second storage.
/// C uses the tokens `bool`, `int`, `uint`, `long`, or `ulong`; a storage type mismatch
/// leaves an undefined type marker at link time.
#[macro_export]
macro_rules! export_var {
    ($(#[$meta:meta])* $vis:vis $name:ident: $ty:ty = $symbol:ident as $id:ident $(;)?) => {
        $(#[$meta])*
        $vis static $name: $crate::module_param::Param<$ty> = {
            $crate::__lunar_storage_type!(@scalar "lunar_rust_export_var.", $id, $ty);
            extern "C" {
                #[link_name = concat!("lunar_rust_export_var_", stringify!($id))]
                static mut STORAGE: $ty;
            }
            // SAFETY: the matching C export macro defines the same scalar under this alias.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
    ($(#[$meta:meta])* $vis:vis $name:ident: $ty:ty = $symbol:ident $(;)?) => {
        $crate::export_var! { $(#[$meta])* $vis $name: $ty = $symbol as $symbol; }
    };
}

#[path = "export/native.rs"]
mod native;

pub use native::*;

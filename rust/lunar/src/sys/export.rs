// SPDX-License-Identifier: GPL-2.0

//! C-ABI exports of Rust functions.
//!
//! A native [`#[lunar::export]`](crate::export) is the default: the build derives the C
//! prototype from the Rust signature and generates the C export wrapper, its kind, namespace and
//! CRC pin from the options. A legacy bridge takes `c_header`: the feature writes
//! its C wrapper with `LUNAR_RUST_EXPORT[_GPL][_AS]` and takes the prototype from its own
//! header. The build checks each wrapper's DWARF signature against the Rust bridge before
//! stripping. To preserve an existing CRC, keep the original prototype, typedefs, export
//! kind and namespace.

/// The backend of [`#[lunar::export]`](crate::export): the native form, or the legacy bridge
/// after `#[c_header]`.
#[doc(hidden)]
#[macro_export]
macro_rules! __export {
    (#[c_header] $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @attrs [] $($rest)* }
    };
    ($($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta [] [] [] [] [] $($rest)* }
    };
}

/// The legacy `c_header` bridges of [`#[lunar::export]`](crate::export).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_export_legacy {
    (@attrs [$($meta:tt)*] #[c_header] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: duplicate #[c_header]");
    };
    (@attrs [$($meta:tt)*] #[gpl] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[gpl]; its C wrapper declares the export");
    };
    (@attrs [$($meta:tt)*] #[namespace $($value:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[namespace]; its C wrapper declares the export");
    };
    (@attrs [$($meta:tt)*] #[crc_pin $($value:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[crc_pin]; its C wrapper declares the export");
    };
    (@attrs [$($meta:tt)*] #[c_return $($value:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[c_return]; its C wrapper declares the export");
    };
    (@attrs [$($meta:tt)*] #[c_type $($value:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[c_type]; its C wrapper declares the export");
    };
    (@attrs [$($meta:tt)*] #[$attr:meta] $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @attrs [$($meta)* #[$attr]] $($rest)* }
    };
    (@attrs [$($meta:tt)*] $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @bridge [$($meta)*] [$($rest)*] $($rest)* }
    };
    // Keep legacy bridges distinct from handlers so signature DWARF survives LLVM folding.
    // A safe declaration takes only a safe handler; `unsafe fn` declarations below opt in.
    (@bridge [$($meta:tt)*] $all:tt $vis:vis fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::__lunar_export_legacy! { @define [] [$($meta)* #[inline(never)]] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? {
            const _: fn($($ty),*) $(-> $ret)? = $handler;
            $handler($($arg),*)
        } }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::__lunar_export_legacy! { @define [] [$($meta)* #[inline(never)]] [$vis] $name as $name ($($arg: $ty),*) $(-> $ret)? {
            const _: fn($($ty),*) $(-> $ret)? = $handler;
            $handler($($arg),*)
        } }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis unsafe fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::__lunar_export_legacy! { @define [unsafe] [$($meta)* #[inline(never)]] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? {
            const _: unsafe fn($($ty),*) $(-> $ret)? = $handler;
            // SAFETY: the C caller satisfies the declared bridge's existing contract.
            unsafe { $handler($($arg),*) }
        } }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis unsafe fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::__lunar_export_legacy! { @define [unsafe] [$($meta)* #[inline(never)]] [$vis] $name as $name ($($arg: $ty),*) $(-> $ret)? {
            const _: unsafe fn($($ty),*) $(-> $ret)? = $handler;
            // SAFETY: the C caller satisfies the declared bridge's existing contract.
            unsafe { $handler($($arg),*) }
        } }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::__lunar_export_legacy! { @define [] [$($meta)*] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? $body }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis unsafe fn $name:ident as $id:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::__lunar_export_legacy! { @define [unsafe] [$($meta)*] [$vis] $name as $id ($($arg: $ty),*) $(-> $ret)? $body }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::__lunar_export_legacy! { @define [] [$($meta)*] [$vis] $name as $name ($($arg: $ty),*) $(-> $ret)? $body }
    };
    (@bridge [$($meta:tt)*] $all:tt $vis:vis unsafe fn $name:ident ($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $crate::__lunar_export_legacy! { @define [unsafe] [$($meta)*] [$vis] $name as $name ($($arg: $ty),*) $(-> $ret)? $body }
    };
    // No form matched: name a parameter attribute, else let rustc report the syntax.
    (@bridge [$($meta:tt)*] [$($all:tt)*] $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @reject $($all)* }
    };
    (@reject ($($inner:tt)*) $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @reject $($inner)* $($rest)* }
    };
    (@reject #[c_type $($value:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge takes no #[c_type]; its C wrapper declares the export");
    };
    (@reject $first:tt $($rest:tt)*) => {
        $crate::__lunar_export_legacy! { @reject $($rest)* }
    };
    (@reject) => {
        ::core::compile_error!("#[lunar::export]: a #[c_header] bridge is [unsafe] fn name [as id](args) [-> R] with a body or => handler;");
    };
    (@define [$($safety:tt)*] [$($meta:tt)*] [$vis:vis] $name:ident as $id:ident ($($arg:ident: $ty:ty),*) $(-> $ret:ty)? $body:block) => {
        const _: () = {
            $($meta)*
            #[export_name = concat!("lunar_rust_export_", stringify!($id))]
            $vis $($safety)* extern "C" fn $name($($arg: $ty),*) $(-> $ret)? $body
        };
    };
}

/// Names the C headers that the generated export file of the exporting object includes, in
/// include order: the headers that declare the C types of the derived prototypes. Write it
/// once in the Rust root of an object with native [`#[lunar::export]`](crate::export)s; the build
/// reads it from the source, and the macro expands to nothing but a literal check.
#[macro_export]
macro_rules! export_headers {
    ($($header:literal),+ $(,)?) => {
        const _: &[&str] = &[$($header),+];
    };
}

/// The backend of [`lunar::export_var!`](crate::export_var): READ_ONCE/WRITE_ONCE access to
/// the C storage that the build generates for the entry.
#[doc(hidden)]
#[macro_export]
macro_rules! __export_var {
    ($(#[$meta:meta])* $vis:vis $name:ident: $ty:ty = $symbol:ident $(;)?) => {
        $(#[$meta])*
        $vis static $name: $crate::module_param::Param<$ty> = {
            $crate::__lunar_storage_type!(@scalar "lunar_rust_export_var.", $symbol, $ty);
            extern "C" {
                #[link_name = concat!("lunar_rust_export_var_", stringify!($symbol))]
                static mut STORAGE: $ty;
            }
            // SAFETY: the generated C definition of the entry holds the same scalar under
            // this alias; the type marker above fails the link otherwise.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
}

#[path = "export/native.rs"]
mod native;

pub use native::*;

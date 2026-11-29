// SPDX-License-Identifier: GPL-2.0

//! Module-local C parameter storage, accessed through READ_ONCE/WRITE_ONCE helpers.
//!
//! Declare storage with `LUNAR_RUST_PARAM` in the module's C file. IDs must include a feature
//! prefix when features can coexist as builtins. `charp` exposes only its pointer snapshot;
//! dereferencing that pointer requires the kernel parameter lock and a live module.

use crate::ffi::c_char;
use crate::{
    bindings,
    sysfs::SysfsBuf, //
};
use core::marker::PhantomData;
use kernel::{
    prelude::*,
    str::CStr, //
};

mod sealed {
    pub trait Sealed {}
}

/// C storage spelling used by the declaration macros' link-time checks.
#[doc(hidden)]
pub enum ScalarType {
    Bool,
    Int,
    Uint,
    Long,
    Ulong,
}

/// Scalar types supported by the C module-parameter ABI (sealed).
pub trait Scalar: sealed::Sealed + Copy {
    /// Identifies the exact C storage type, including signedness and bool.
    #[doc(hidden)]
    const C_TYPE: ScalarType;

    /// Reads live C scalar storage with READ_ONCE.
    ///
    /// # Safety
    ///
    /// `ptr` points to aligned, initialized C storage of this exact type for the call.
    unsafe fn read(ptr: *const Self) -> Self;

    /// Writes live C scalar storage with WRITE_ONCE.
    ///
    /// # Safety
    ///
    /// `ptr` points to aligned, writable C storage of this exact type for the call.
    unsafe fn write(ptr: *mut Self, value: Self);
}

macro_rules! scalar {
    ($ty:ty, $kind:ident, $read:ident, $write:ident) => {
        impl sealed::Sealed for $ty {}
        impl Scalar for $ty {
            const C_TYPE: ScalarType = ScalarType::$kind;
            unsafe fn read(ptr: *const Self) -> Self {
                // SAFETY: the caller guarantees live, correctly typed C storage.
                unsafe { bindings::$read(ptr) }
            }
            unsafe fn write(ptr: *mut Self, value: Self) {
                // SAFETY: the caller guarantees live, correctly typed writable C storage.
                unsafe { bindings::$write(ptr, value) }
            }
        }
    };
}

scalar!(bool, Bool, shim_read_bool, shim_write_bool);

scalar!(i32, Int, shim_read_int, shim_write_int);

scalar!(u32, Uint, shim_read_uint, shim_write_uint);

scalar!(isize, Long, shim_read_long, shim_write_long);

scalar!(usize, Ulong, shim_read_ulong, shim_write_ulong);

/// A module-local scalar parameter or exported C variable.
pub struct Param<T: Scalar> {
    ptr: fn() -> *mut T,
    _type: PhantomData<T>,
}

impl<T: Scalar> Param<T> {
    /// Creates a view of permanent C scalar storage, for the declaration macros.
    ///
    /// # Safety
    ///
    /// `ptr()` always returns live, aligned, initialized writable C storage of exactly `T`.
    /// The storage must outlive every use of the returned view (normally the defining module).
    #[doc(hidden)]
    pub const unsafe fn new(ptr: fn() -> *mut T) -> Self {
        Self {
            ptr,
            _type: PhantomData,
        }
    }

    /// Samples the scalar using READ_ONCE.
    pub fn get(&self) -> T {
        // SAFETY: constructor/declaration macro guarantees live C storage of T.
        unsafe { T::read((self.ptr)()) }
    }

    /// Stores the scalar using WRITE_ONCE. This is not a read-modify-write operation.
    pub fn set(&self, value: T) {
        // SAFETY: constructor/declaration macro guarantees writable C storage of T.
        unsafe { T::write((self.ptr)(), value) };
    }
}

/// A read-only snapshot accessor for a C `charp` parameter's pointer.
pub struct Charp {
    ptr: fn() -> *const *mut c_char,
}

impl Charp {
    /// Creates an accessor to live C `char *` storage.
    ///
    /// # Safety
    ///
    /// `ptr()` returns valid initialized C pointer storage throughout every use of this view.
    #[doc(hidden)]
    pub const unsafe fn new(ptr: fn() -> *const *mut c_char) -> Self {
        Self { ptr }
    }

    /// Reads the pointer using READ_ONCE; NULL is permitted.
    ///
    /// To use the pointee, hold `kernel_param_lock(THIS_MODULE)` against concurrent charp writes
    /// and keep the defining module loaded. This returns no Rust reference to mutable C memory.
    pub fn get(&self) -> *const c_char {
        // SAFETY: constructor guarantees the pointer storage remains live.
        unsafe { bindings::shim_read_charp((self.ptr)()) }
    }
}

/// Fixed callback-parameter interface. Callbacks execute under the kernel parameter lock.
pub trait ParamCb {
    /// Parses a NUL-terminated parameter value without retaining a reference to it.
    fn set(value: &CStr) -> Result;

    /// Writes at most one sysfs text page and returns its length, excluding the NUL.
    fn get(buf: &mut SysfsBuf<'_>) -> Result<usize>;
}

/// Retains a relocation to the C storage type marker, even for an unused accessor.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_storage_type {
    (@scalar $prefix:literal, $id:ident, $ty:ty) => {
        extern "C" {
            #[link_name = concat!($prefix, stringify!($id), ".bool")]
            static TYPE_BOOL: u8;
            #[link_name = concat!($prefix, stringify!($id), ".int")]
            static TYPE_INT: u8;
            #[link_name = concat!($prefix, stringify!($id), ".uint")]
            static TYPE_UINT: u8;
            #[link_name = concat!($prefix, stringify!($id), ".long")]
            static TYPE_LONG: u8;
            #[link_name = concat!($prefix, stringify!($id), ".ulong")]
            static TYPE_ULONG: u8;
        }
        #[used]
        static STORAGE_TYPE: &u8 = {
            use $crate::module_param::ScalarType;
            // SAFETY: the matching C macro defines an immutable byte marker. A different
            // C storage type leaves the selected symbol undefined and fails linking.
            unsafe {
                match <$ty as $crate::module_param::Scalar>::C_TYPE {
                    ScalarType::Bool => &TYPE_BOOL,
                    ScalarType::Int => &TYPE_INT,
                    ScalarType::Uint => &TYPE_UINT,
                    ScalarType::Long => &TYPE_LONG,
                    ScalarType::Ulong => &TYPE_ULONG,
                }
            }
        };
    };
    (@charp $prefix:literal, $id:ident) => {
        extern "C" {
            #[link_name = concat!($prefix, stringify!($id), ".charp")]
            static TYPE_CHARP: u8;
        }
        // SAFETY: the C macro defines this immutable byte only for charp storage.
        #[used]
        static STORAGE_TYPE: &u8 = unsafe { &TYPE_CHARP };
    };
}

/// Declares a module-local scalar parameter view; `charp` has only `get()`.
/// A C/Rust storage type mismatch leaves an undefined type marker at link time.
#[macro_export]
macro_rules! module_param {
    ($(#[$meta:meta])* $vis:vis static $name:ident: charp = $id:ident;) => {
        $(#[$meta])*
        $vis static $name: $crate::module_param::Charp = {
            $crate::__lunar_storage_type!(@charp "lunar_rust_param.", $id);
            extern "C" { #[link_name = stringify!($id)] static mut STORAGE: *mut $crate::ffi::c_char; }
            // SAFETY: LUNAR_RUST_PARAM(charp, ..., id, ...) defines this module's storage.
            unsafe { $crate::module_param::Charp::new(|| ::core::ptr::addr_of!(STORAGE)) }
        };
    };
    ($(#[$meta:meta])* $vis:vis static $name:ident: $ty:ty = $id:ident;) => {
        $(#[$meta])*
        $vis static $name: $crate::module_param::Param<$ty> = {
            $crate::__lunar_storage_type!(@scalar "lunar_rust_param.", $id, $ty);
            extern "C" { #[link_name = stringify!($id)] static mut STORAGE: $ty; }
            // SAFETY: LUNAR_RUST_PARAM of the same type/id defines this module's storage.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
}

/// Generates the Rust functions called by `LUNAR_RUST_PARAM_CB(id, name, perm)`.
#[macro_export]
macro_rules! module_param_cb {
    ($id:ident: $handler:ty) => {
        const _: () = {
            #[export_name = concat!("lunar_rust_param_", stringify!($id), "_set")]
            unsafe extern "C" fn set(value: *const $crate::ffi::c_char) -> $crate::ffi::c_int {
                // SAFETY: kernel_param_ops.set supplies a live terminated kernel string.
                let value = unsafe { ::kernel::str::CStr::from_char_ptr(value) };
                <$handler as $crate::module_param::ParamCb>::set(value)
                    .map_or_else(|e| e.to_errno(), |()| 0)
            }
            #[export_name = concat!("lunar_rust_param_", stringify!($id), "_get")]
            unsafe extern "C" fn get(buf: *mut $crate::ffi::c_char) -> $crate::ffi::c_int {
                // SAFETY: kernel_param_ops.get supplies an exclusive sysfs page.
                let mut buf = unsafe { $crate::sysfs::SysfsBuf::from_raw(buf) };
                match <$handler as $crate::module_param::ParamCb>::get(&mut buf) {
                    Ok(n) if n <= buf.len() => n as $crate::ffi::c_int,
                    Ok(_) => ::kernel::error::code::EINVAL.to_errno(),
                    Err(e) => e.to_errno(),
                }
            }
        };
    };
}

#[path = "module_param/native.rs"]
mod native;

#[doc(hidden)]
pub use native::{
    info_bytes,
    info_len,
    name_bytes,
    name_len,
    permissions,
    Descriptor,
    Operations, //
};
pub use native::{
    CharpGuard,
    CharpSnapshot,
    NativeCharp, //
};

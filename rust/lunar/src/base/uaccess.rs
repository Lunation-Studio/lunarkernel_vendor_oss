// SPDX-License-Identifier: GPL-2.0

//! User-space memory: an address type and bounds-checked copies.
//!
//! [`UserPtr`] is the same type on 6.12 and 6.18 (the kernel crate has an integer on 6.12 and
//! a struct on 6.18). Every access goes through `copy_from_user`/`copy_to_user` and fails with
//! `EFAULT` on a bad address:
//!
//! ```ignore
//! use lunar::uaccess::UserPtr;
//!
//! #[repr(C)]
//! #[derive(Clone, Copy, Default)]
//! struct Info {
//!     pid: i32,
//!     flags: u32,
//! }
//! // SAFETY: plain integers; every bit pattern is valid and there is no padding.
//! unsafe impl lunar::transmute::FromBytes for Info {}
//!
//! fn ioctl_get(arg: usize) -> Result<Info> {
//!     UserPtr::from_addr(arg).read()
//! }
//! ```
//!
//! The C equivalent is `copy_from_user(&info, (void __user *)arg, sizeof(info))` plus the
//! `-EFAULT` check.

use crate::{
    error::Result,
    ffi::c_void,
    transmute::{
        AsBytes,
        FromBytes, //
    }, //
};
use core::mem::size_of;

pub use kernel::uaccess::{
    UserSlice,
    UserSliceReader,
    UserSliceWriter, //
};

/// An address in user space, the Rust form of a C `void __user *`.
///
/// It is never dereferenced in the kernel; [`UserPtr::slice`] and the typed copies check every
/// access.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserPtr(*mut c_void);

impl UserPtr {
    /// The user address `addr`, such as an ioctl argument.
    #[inline]
    pub fn from_addr(addr: usize) -> Self {
        Self(addr as *mut c_void)
    }

    /// The user address that a C `void __user *` holds.
    #[inline]
    pub fn from_ptr(ptr: *mut c_void) -> Self {
        Self(ptr)
    }

    /// The address as an integer.
    #[inline]
    pub fn addr(self) -> usize {
        self.0 as usize
    }

    /// The address as a raw pointer, for passing it back to C.
    #[inline]
    pub fn as_mut_ptr(self) -> *mut c_void {
        self.0
    }

    /// The address as a raw const pointer, for passing it back to C.
    #[inline]
    pub fn as_const_ptr(self) -> *const c_void {
        self.0
    }

    /// Whether the address is NULL; some interfaces treat NULL differently from a bad address.
    #[inline]
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }

    /// The address `bytes` further on, wrapping around the address space instead of panicking.
    #[inline]
    pub fn wrapping_byte_add(self, bytes: usize) -> Self {
        Self(self.0.wrapping_byte_add(bytes))
    }

    /// The `len` bytes at this address, for reading or writing.
    #[inline]
    pub fn slice(self, len: usize) -> UserSlice {
        UserSlice::new(crate::compat::user_ptr(self.0), len)
    }

    /// Copies a `T` from this address.
    #[inline]
    pub fn read<T: FromBytes>(self) -> Result<T> {
        self.slice(size_of::<T>()).reader().read()
    }

    /// Copies `value` to this address.
    #[inline]
    pub fn write<T: AsBytes>(self, value: &T) -> Result {
        self.slice(size_of::<T>()).writer().write(value)
    }
}

impl From<usize> for UserPtr {
    #[inline]
    fn from(addr: usize) -> Self {
        Self::from_addr(addr)
    }
}

impl From<*mut c_void> for UserPtr {
    #[inline]
    fn from(ptr: *mut c_void) -> Self {
        Self::from_ptr(ptr)
    }
}

impl From<crate::miscdevice::UserArg> for UserPtr {
    #[inline]
    fn from(arg: crate::miscdevice::UserArg) -> Self {
        Self::from_addr(arg.value())
    }
}

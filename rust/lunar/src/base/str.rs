// SPDX-License-Identifier: GPL-2.0

//! Strings.

use core::{
    fmt,
    ops::Deref, //
};

/// A borrowed, NUL-terminated C string.
pub use core::ffi::CStr;

/// An owned, NUL-terminated string in the kernel heap.
///
/// Build one with `CString::try_from_fmt(fmt!("..."))` or from a firmware property; it
/// dereferences to the prelude's `CStr`, which lunar's interfaces take.
pub struct CString(kernel::str::CString);

impl CString {
    /// Formats a C string in the kernel heap.
    pub fn try_from_fmt(args: fmt::Arguments<'_>) -> crate::error::Result<Self> {
        kernel::str::CString::try_from_fmt(args).map(Self::from_kernel)
    }

    pub(crate) fn from_kernel(value: kernel::str::CString) -> Self {
        Self(value)
    }
}

impl Deref for CString {
    type Target = CStr;

    fn deref(&self) -> &CStr {
        match CStr::from_bytes_with_nul(crate::compat::kernel_cstr_bytes(&self.0)) {
            Ok(value) => value,
            Err(_) => unreachable!(),
        }
    }
}

impl fmt::Debug for CString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}

impl TryFrom<&CStr> for CString {
    type Error = crate::error::Error;

    fn try_from(value: &CStr) -> Result<Self, Self::Error> {
        Ok(Self(as_kernel(value).try_into()?))
    }
}

pub(crate) const fn as_kernel(value: &CStr) -> &kernel::str::CStr {
    match kernel::str::CStr::from_bytes_with_nul(value.to_bytes_with_nul()) {
        Ok(value) => value,
        Err(_) => unreachable!(),
    }
}

/// Formats a C string as printable ASCII with the kernel's byte escapes.
pub fn display(value: &CStr) -> impl fmt::Display + '_ {
    as_kernel(value)
}

/// Builds a C string from a string expression accepted by `concat!`.
#[doc(hidden)]
#[macro_export]
macro_rules! __c_str {
    ($text:expr) => {{
        const VALUE: &::core::ffi::CStr =
            match ::core::ffi::CStr::from_bytes_with_nul(concat!($text, "\0").as_bytes()) {
                Ok(value) => value,
                Err(_) => panic!("invalid C string"),
            };
        VALUE
    }};
}

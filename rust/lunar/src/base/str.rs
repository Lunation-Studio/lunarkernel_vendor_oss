// SPDX-License-Identifier: GPL-2.0

//! Strings.

/// An owned, NUL-terminated string in the kernel heap.
///
/// Build one with `CString::try_from_fmt(fmt!("..."))` or from a firmware property; it
/// dereferences to the prelude's `CStr`, which lunar's interfaces take.
pub use kernel::str::CString;

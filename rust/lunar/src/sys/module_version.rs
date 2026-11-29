// SPDX-License-Identifier: GPL-2.0

//! Module version metadata, including the builtin sysfs attribute.

use crate::bindings;
use kernel::{
    c_str,
    str::CStr, //
};

/// Statically allocated C `module_version_attribute`.
#[repr(transparent)]
pub struct Version(bindings::module_version_attribute);

// SAFETY: Only immutable metadata and the native read-only show function are exposed.
unsafe impl Sync for Version {}

impl Version {
    /// Creates metadata for the builtin loader's version attribute table.
    pub const fn new(module: &'static CStr, version: &'static CStr) -> Self {
        Self(bindings::module_version_attribute {
            mattr: bindings::module_attribute {
                attr: bindings::attribute {
                    name: c_str!("version").as_char_ptr(),
                    mode: 0o444,
                    // SAFETY: The optional lockdep members accept static zero initialization.
                    ..unsafe { core::mem::MaybeUninit::zeroed().assume_init() }
                },
                show: Some(bindings::__modver_version_show),
                store: None,
                setup: None,
                test: None,
                free: None,
            },
            module_name: module.as_char_ptr(),
            version: version.as_char_ptr(),
        })
    }
}

/// Emits the native module version and builtin read-only sysfs entry.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! module_version {
    ($module:literal, $version:literal) => {
        const _: () = {
            #[cfg(MODULE)]
            const TEXT: &str = concat!("version=", $version, "\0");
            #[cfg(not(MODULE))]
            const TEXT: &str = concat!($module, ".version=", $version, "\0");
            #[used(compiler)]
            #[link_section = ".modinfo"]
            static INFO: [u8; TEXT.len()] = $crate::module_version::bytes(TEXT);

            #[cfg(all(not(MODULE), CONFIG_SYSFS))]
            #[used(compiler)]
            #[link_section = "__modver"]
            static ATTRIBUTE: $crate::module_version::Version =
                $crate::module_version::Version::new(
                    ::kernel::c_str!($module),
                    ::kernel::c_str!($version),
                );
        };
    };
}

/// Copies modinfo into an aligned byte array in the caller's static section.
pub const fn bytes<const N: usize>(text: &str) -> [u8; N] {
    assert!(N == text.len());
    let mut out = [0; N];
    let mut index = 0;
    while index < N {
        out[index] = text.as_bytes()[index];
        index += 1;
    }
    out
}

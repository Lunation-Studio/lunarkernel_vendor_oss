// SPDX-License-Identifier: GPL-2.0

//! Module version metadata, including the builtin sysfs attribute.

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __module_version {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         module: $module:literal, version: $version:literal, },)*) => {
        $($($attrs)*
        const _: () = {
            #[cfg(MODULE)]
            const TEXT: &str = concat!("version=", $version, "\0");
            #[cfg(not(MODULE))]
            const TEXT: &str = concat!($module, ".version=", $version, "\0");
            #[used]
            #[link_section = ".modinfo"]
            static INFO: [u8; TEXT.len()] = $crate::module_version::bytes(TEXT);

            #[cfg(all(not(MODULE), CONFIG_SYSFS))]
            $crate::__module_version!(@attribute $module $version);
        };)*
    };
    (@attribute $module:literal $version:literal) => {
        #[repr(transparent)]
        struct Version($crate::bindings::module_version_attribute);

        // SAFETY: Only immutable metadata and the native read-only show function are exposed.
        unsafe impl Sync for Version {}

        #[used]
        #[link_section = "__modver"]
        static ATTRIBUTE: Version = Version($crate::bindings::module_version_attribute {
            mattr: $crate::bindings::module_attribute {
                attr: $crate::bindings::attribute {
                    name: c"version".as_ptr().cast(),
                    mode: $crate::Perm::READ_ONLY.mode(),
                    // SAFETY: The optional lockdep members accept static zero initialization.
                    ..unsafe { ::core::mem::MaybeUninit::zeroed().assume_init() }
                },
                show: Some($crate::bindings::__modver_version_show),
                store: None,
                setup: None,
                test: None,
                free: None,
            },
            module_name: $crate::__c_str!($module).as_ptr().cast(),
            version: $crate::__c_str!($version).as_ptr().cast(),
        });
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

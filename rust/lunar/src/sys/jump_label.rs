// SPDX-License-Identifier: GPL-2.0

//! Static branches for default-disabled Linux static keys.

/// Tests an initially false static key with `static_branch_likely` polarity.
///
/// The arguments identify a C static, its type and the field of type `static_key`.
/// On arm64 with jump labels, the disabled key branches over the true path. Enabling the
/// key patches that branch to a NOP, as in `include/linux/jump_label.h`.
///
/// # Safety
/// The caller must pass the `key` field of a real, initially false C static key.
#[macro_export]
macro_rules! static_branch_likely {
    ($key:path, $keytyp:ty, $field:ident) => {{
        let key: *const $keytyp = ::core::ptr::addr_of!($key);
        let _key: *const $crate::bindings::static_key = ::core::ptr::addr_of!((*key).$field);

        #[cfg(all(CONFIG_ARM64, CONFIG_JUMP_LABEL))]
        let enabled = 'branch: {
            ::kernel::asm!(
                concat!(
                    "1: b {disabled}\n",
                    ".pushsection __jump_table, \"aw\"\n",
                    ".align 3\n",
                    ".long 1b - ., {disabled} - .\n",
                    ".quad {symbol} + {offset} + 1 - .\n",
                    ".popsection",
                );
                disabled = label { break 'branch false; },
                symbol = sym $key,
                offset = const ::core::mem::offset_of!($keytyp, $field),
            );
            break 'branch true;
        };

        #[cfg(not(all(CONFIG_ARM64, CONFIG_JUMP_LABEL)))]
        let enabled = $crate::bindings::static_key_count(_key.cast_mut()) > 0;
        enabled
    }};
}

pub use kernel::jump_label::static_branch_unlikely;
pub use static_branch_likely;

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

/// The storage of a `struct static_key`, with the layout of the C structure.
#[repr(C)]
struct Raw {
    /// `atomic_t enabled`.
    enabled: core::sync::atomic::AtomicI32,
    /// The union of `type`, `entries` and `next`; the jump label core writes it.
    #[cfg(CONFIG_JUMP_LABEL)]
    entries: core::cell::UnsafeCell<usize>,
}

const _: () = {
    use core::mem::{
        align_of,
        offset_of,
        size_of, //
    };
    assert!(size_of::<Raw>() == size_of::<crate::bindings::static_key>());
    assert!(align_of::<Raw>() == align_of::<crate::bindings::static_key>());
    assert!(offset_of!(Raw, enabled) == offset_of!(crate::bindings::static_key, enabled));
};

#[cfg(CONFIG_JUMP_LABEL)]
const _: () = {
    assert!(crate::bindings::JUMP_TYPE_FALSE == 0);
    assert!(crate::bindings::JUMP_TYPE_TRUE == 1);
};

/// A static key that Rust defines (C `struct static_key` inside `DEFINE_STATIC_KEY_FALSE()` or
/// `DEFINE_STATIC_KEY_TRUE()`). Declare it with [`static_key!`](crate::static_key!), which also
/// gives it the branches `likely()` and `unlikely()`; this type holds the parts that do not
/// patch code.
///
/// | lunar | C |
/// |---|---|
/// | `FAST.enabled()` | `static_key_enabled(&fast)` |
/// | `FAST.enable()` | `static_branch_enable(&fast)` |
/// | `FAST.disable()` | `static_branch_disable(&fast)` |
#[repr(transparent)]
pub struct StaticKey(Raw);

// SAFETY: The kernel changes the key only with atomic operations under its jump label lock;
// Rust reads `enabled` atomically and never touches the rest.
unsafe impl Sync for StaticKey {}

impl StaticKey {
    /// `STATIC_KEY_INIT_TRUE` or `STATIC_KEY_INIT_FALSE`; used by
    /// [`static_key!`](crate::static_key!).
    #[doc(hidden)]
    pub const fn __new(default: bool) -> Self {
        Self(Raw {
            enabled: core::sync::atomic::AtomicI32::new(default as i32),
            // JUMP_TYPE_TRUE or JUMP_TYPE_FALSE, without entries yet.
            #[cfg(CONFIG_JUMP_LABEL)]
            entries: core::cell::UnsafeCell::new(default as usize),
        })
    }

    fn as_ptr(&self) -> *mut crate::bindings::static_key {
        core::ptr::from_ref(self).cast_mut().cast()
    }

    /// Whether the key is enabled now (C `static_key_enabled()`), read without patching. A key
    /// that is being enabled counts as enabled, as in C.
    #[inline]
    pub fn enabled(&self) -> bool {
        let count = self.0.enabled.load(core::sync::atomic::Ordering::Relaxed);
        // kernel/jump_label.c static_key_count(): -1 while the first enable is in progress.
        #[cfg(CONFIG_JUMP_LABEL)]
        let count = if count >= 0 { count } else { 1 };
        count > 0
    }

    /// Enables the key and patches every branch on it (C `static_branch_enable()`). Does
    /// nothing when it is enabled already.
    ///
    /// May sleep: it takes the CPU hotplug and jump label locks. Call it in process context,
    /// without spinlocks held, preemption or interrupts disabled, or the CPU hotplug lock held.
    pub fn enable(&self) {
        // SAFETY: self is a static key of the declared layout at a permanent address.
        unsafe { crate::bindings::static_key_enable(self.as_ptr()) };
    }

    /// Disables the key and patches every branch on it (C `static_branch_disable()`). Does
    /// nothing when it is disabled already.
    ///
    /// May sleep, as [`enable`](Self::enable).
    pub fn disable(&self) {
        // SAFETY: self is a static key of the declared layout at a permanent address.
        unsafe { crate::bindings::static_key_disable(self.as_ptr()) };
    }
}

/// The definitions of [`static_key!`](crate::static_key!).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
#[allow_internal_unstable(asm_goto)]
macro_rules! __static_key {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident, ty: $ty:ident,
         default: $default:tt, },)*) => {
        $($crate::__static_key!(@one [$($attrs)*] [$vis] $name $ty $default);)*
    };
    (@one [$($attrs:tt)*] [$vis:vis] $name:ident $ty:ident $default:tt) => {
        $($attrs)*
        #[doc(hidden)]
        #[expect(non_camel_case_types, reason = "the hidden type is named after the key")]
        #[repr(transparent)]
        $vis struct $ty($crate::jump_label::StaticKey);

        $($attrs)*
        $vis static $name: $ty = $ty($crate::jump_label::StaticKey::__new($default));

        $($attrs)*
        impl $ty {
            /// Whether the key is enabled, laid out for the enabled case (C
            /// `static_branch_likely()`): the enabled path is the fall-through.
            #[inline(always)]
            pub fn likely(&self) -> bool {
                #[cfg(all(CONFIG_ARM64, CONFIG_JUMP_LABEL))]
                let enabled = $crate::__static_key!(@likely $name $default);
                #[cfg(not(all(CONFIG_ARM64, CONFIG_JUMP_LABEL)))]
                let enabled = self.0.enabled();
                enabled
            }

            /// Whether the key is enabled, laid out for the disabled case (C
            /// `static_branch_unlikely()`): the disabled path is the fall-through.
            #[inline(always)]
            pub fn unlikely(&self) -> bool {
                #[cfg(all(CONFIG_ARM64, CONFIG_JUMP_LABEL))]
                let enabled = $crate::__static_key!(@unlikely $name $default);
                #[cfg(not(all(CONFIG_ARM64, CONFIG_JUMP_LABEL)))]
                let enabled = self.0.enabled();
                enabled
            }
        }

        $($attrs)*
        impl ::core::ops::Deref for $ty {
            type Target = $crate::jump_label::StaticKey;

            #[inline(always)]
            fn deref(&self) -> &$crate::jump_label::StaticKey {
                &self.0
            }
        }
    };
    // include/linux/jump_label.h static_branch_likely() of a static_key_true:
    // !arch_static_branch(&key, true).
    (@likely $name:ident true) => {
        !$crate::__static_key!(@arch $name "nop" "1")
    };
    // static_branch_likely() of a static_key_false: !arch_static_branch_jump(&key, true).
    (@likely $name:ident false) => {
        !$crate::__static_key!(@arch $name "b {taken}" "1")
    };
    // static_branch_unlikely() of a static_key_true: arch_static_branch_jump(&key, false).
    (@unlikely $name:ident true) => {
        $crate::__static_key!(@arch $name "b {taken}" "0")
    };
    // static_branch_unlikely() of a static_key_false: arch_static_branch(&key, false).
    (@unlikely $name:ident false) => {
        $crate::__static_key!(@arch $name "nop" "0")
    };
    // arch/arm64/include/asm/jump_label.h: the instruction, then a jump entry of the code
    // address, the target and the key address plus the branch bit, all relative.
    (@arch $name:ident $insn:literal $branch:literal) => {
        'arch: {
            // SAFETY: The asm emits one instruction and a `__jump_table` entry for the static
            // key $name, as the C arch_static_branch() and arch_static_branch_jump() do; the
            // jump label core patches the instruction between `nop` and `b` with the key. It
            // touches no registers, memory or stack and either falls through or jumps to the
            // label.
            unsafe {
                ::core::arch::asm!(
                    concat!(
                        "1: ", $insn, "\n",
                        ".pushsection __jump_table, \"aw\"\n",
                        ".align 3\n",
                        ".long 1b - ., {taken} - .\n",
                        ".quad {key} + ", $branch, " - .\n",
                        ".popsection",
                    ),
                    taken = label {
                        break 'arch true;
                    },
                    key = sym $name,
                    options(nostack, preserves_flags),
                )
            };
            false
        }
    };
}

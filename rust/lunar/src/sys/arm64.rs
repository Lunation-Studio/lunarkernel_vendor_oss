// SPDX-License-Identifier: GPL-2.0

//! What C code on arm64 gets from inline functions: the capability branches that boot code
//! patches.

/// Whether to use the LSE atomics in inline asm: C `system_uses_lse_atomics()`, except in
/// KASAN builds. Like C `alternative_has_cap_likely()` (asm/alternative-macros.h), this is a
/// branch to the false path that boot code patches to a NOP once every CPU has them.
#[cfg(all(
    CONFIG_ARM64_LSE_ATOMICS,
    not(CONFIG_KASAN_GENERIC),
    not(CONFIG_KASAN_SW_TAGS),
))]
#[inline(always)]
pub(crate) fn has_lse() -> bool {
    'lse: {
        // SAFETY: The branch and the NOP that replaces it leave memory, the stack and the
        // flags alone. The `.altinstructions` entry is that of C `ALTERNATIVE_CB("b no", cap,
        // alt_cb_patch_nops)`: the branch's offset, the callback's offset, the capability with
        // the callback bit (`ARM64_CB_BIT`), the branch's length and no replacement code.
        unsafe {
            core::arch::asm!(
                "1: b {no}",
                "2:",
                ".pushsection .altinstructions, \"a\"",
                ".word 1b - .",
                ".word {patch} - .",
                ".hword {cap}",
                ".byte 2b - 1b",
                ".byte 0",
                ".popsection",
                cap = const (1 << 15) | crate::bindings::ARM64_HAS_LSE_ATOMICS,
                patch = sym crate::bindings::alt_cb_patch_nops,
                no = label {
                    break 'lse false;
                },
                options(nomem, nostack, preserves_flags),
            )
        };
        true
    }
}

/// Always false without `CONFIG_ARM64_LSE_ATOMICS`, and in KASAN builds (generic or software
/// tags), so that callers take Rust's atomics, which KASAN checks as it checks the C atomics:
/// an access from inline asm goes past it.
#[cfg(not(all(
    CONFIG_ARM64_LSE_ATOMICS,
    not(CONFIG_KASAN_GENERIC),
    not(CONFIG_KASAN_SW_TAGS),
)))]
#[inline(always)]
pub(crate) fn has_lse() -> bool {
    false
}

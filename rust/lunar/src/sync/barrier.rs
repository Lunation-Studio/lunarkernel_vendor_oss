// SPDX-License-Identifier: GPL-2.0

//! SMP memory barriers: C `smp_mb()`, `smp_wmb()` and `smp_rmb()`.
//!
//! The same functions as the 6.18 `kernel::sync::barrier`, which lunar re-exports there. Each
//! one is also a compiler barrier, as in C. On arm64 they are `dmb ish`, `dmb ishst` and
//! `dmb ishld`, inlined into the caller; on other architectures each is a full fence, which is at
//! least as strong.
//!
//! ```ignore
//! use lunar::sync::barrier::smp_wmb;
//!
//! node.init();
//! smp_wmb(); // C: smp_wmb();
//! publish(node);
//! ```

/// Emits the arm64 barrier `$arm64`, or a full fence on other architectures.
macro_rules! barrier {
    ($arm64:literal) => {{
        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: the barrier accesses no memory; without `nomem` the asm is also a compiler
            // barrier.
            unsafe { core::arch::asm!($arm64, options(nostack, preserves_flags)) };
        }
        #[cfg(not(target_arch = "aarch64"))]
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    }};
}

/// A full SMP memory barrier (C `smp_mb()`).
#[inline(always)]
pub fn smp_mb() {
    barrier!("dmb ish");
}

/// An SMP store barrier (C `smp_wmb()`).
#[inline(always)]
pub fn smp_wmb() {
    barrier!("dmb ishst");
}

/// An SMP load barrier (C `smp_rmb()`).
#[inline(always)]
pub fn smp_rmb() {
    barrier!("dmb ishld");
}

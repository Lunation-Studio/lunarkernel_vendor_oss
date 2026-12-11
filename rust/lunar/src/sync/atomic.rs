// SPDX-License-Identifier: GPL-2.0

//! Atomic operations in the form the C ones take on arm64: one LSE instruction on CPUs that
//! have them. Rust's own atomics build load/store-exclusive loops for the kernel target, which
//! cost more on every call. KASAN builds use Rust's atomics, which KASAN checks.

use core::sync::atomic::{
    AtomicI32,
    AtomicI64,
    AtomicIsize,
    Ordering, //
};

/// Adding to a counter that nobody orders against: C `atomic_add()`, `atomic64_add()` and
/// `atomic_long_add()`.
///
/// ```ignore
/// use lunar::sync::atomic::AtomicAdd;
///
/// HITS.add(1); // atomic_long_add(1, &hits)
/// ```
pub trait AtomicAdd: private::Sealed {
    /// The type of the counter's value.
    type Value;

    /// Adds `val` with no ordering, without reading the result.
    fn add(&self, val: Self::Value);
}

mod private {
    pub trait Sealed {}
}

macro_rules! impl_add {
    ($($atomic:ty, $value:ty, $reg:literal;)*) => {$(
        impl private::Sealed for $atomic {}

        impl AtomicAdd for $atomic {
            type Value = $value;

            #[inline(always)]
            fn add(&self, val: $value) {
                #[cfg(CONFIG_ARM64)]
                if crate::arm64::has_lse() {
                    // SAFETY: An atomic add to a live, aligned counter, which the CPUs support
                    // (`has_lse`); it orders nothing, as C `atomic_add()`. The default clobbers
                    // make it a compiler barrier as well, which C `atomic_add()` is not.
                    unsafe {
                        core::arch::asm!(
                            ".arch_extension lse",
                            concat!("stadd {val:", $reg, "}, [{ptr}]"),
                            val = in(reg) val,
                            ptr = in(reg) self.as_ptr(),
                            options(nostack, preserves_flags),
                        )
                    };
                    return;
                }
                self.fetch_add(val, Ordering::Relaxed);
            }
        }
    )*};
}

impl_add! {
    AtomicI32, i32, "w";
    AtomicI64, i64, "x";
    AtomicIsize, isize, "x";
}

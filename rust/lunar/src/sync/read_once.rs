// SPDX-License-Identifier: GPL-2.0

//! Single, relaxed scalar samples of storage shared with C.

macro_rules! read_once {
    ($name:ident, $ty:ty, $arm64:literal, $x86:literal, $x86_reg:ident, $riscv:literal,
     $loongarch:literal, $arm:literal) => {
        /// Samples one native-width value, as with C's `READ_ONCE`.
        ///
        /// # Safety
        /// `base` plus `OFFSET` must be live, readable, naturally aligned storage of
        /// the return type. The caller must tolerate stale samples and ensure the C
        /// writers' access widths and lifetimes are compatible with this load. This
        /// does not supply ordering or a consistent snapshot of multiple fields.
        #[inline(always)]
        pub unsafe fn $name<const OFFSET: usize>(base: *const u8) -> $ty {
            let value;
            // SAFETY: The caller guarantees the C storage is valid for this aligned scalar load.
            // The assembly issues one load without creating a Rust atomic reference or relying
            // on the Rust compiler's treatment of races between atomic and plain accesses.
            unsafe {
                #[cfg(target_arch = "aarch64")]
                if OFFSET % size_of::<$ty>() == 0 && OFFSET / size_of::<$ty>() < 4096 {
                    core::arch::asm!(
                        $arm64, base = in(reg) base, offset = const OFFSET,
                        value = lateout(reg) value, options(nostack, preserves_flags, readonly),
                    );
                    return value;
                }

                let field = base.add(OFFSET);
                #[cfg(target_arch = "aarch64")]
                core::arch::asm!(
                    $arm64, base = in(reg) field, offset = const 0,
                    value = lateout(reg) value, options(nostack, preserves_flags, readonly),
                );
                #[cfg(target_arch = "x86_64")]
                core::arch::asm!(
                    $x86, field = in(reg) field, value = lateout($x86_reg) value,
                    options(nostack, preserves_flags, readonly),
                );
                #[cfg(target_arch = "riscv64")]
                core::arch::asm!(
                    $riscv, field = in(reg) field, value = lateout(reg) value,
                    options(nostack, preserves_flags, readonly),
                );
                #[cfg(target_arch = "loongarch64")]
                core::arch::asm!(
                    $loongarch, field = in(reg) field, value = lateout(reg) value,
                    options(nostack, preserves_flags, readonly),
                );
                #[cfg(target_arch = "arm")]
                core::arch::asm!(
                    $arm, field = in(reg) field, value = lateout(reg) value,
                    options(nostack, preserves_flags, readonly),
                );
            }
            value
        }
    };
}

read_once!(
    read_u8,
    u8,
    "ldrb {value:w}, [{base}, #{offset}]",
    "mov {value}, byte ptr [{field}]",
    reg_byte,
    "lbu {value}, 0({field})",
    "ld.bu {value}, {field}, 0",
    "ldrb {value}, [{field}]"
);

/// Stores a byte shared with C, without supplying memory ordering.
///
/// # Safety
/// `address` must point to live writable byte storage with compatible concurrent access widths.
#[inline(always)]
pub(crate) unsafe fn write_u8(address: *mut u8, byte: u8) {
    // SAFETY: the caller guarantees the storage and this uses a single byte access.
    unsafe {
        #[cfg(target_arch = "aarch64")]
        core::arch::asm!("strb {byte:w}, [{address}]", address = in(reg) address,
            byte = in(reg) u32::from(byte), options(nostack, preserves_flags));
        #[cfg(target_arch = "x86_64")]
        core::arch::asm!("mov byte ptr [{address}], {byte}", address = in(reg) address,
            byte = in(reg_byte) byte, options(nostack, preserves_flags));
        #[cfg(target_arch = "riscv64")]
        core::arch::asm!("sb {byte}, 0({address})", address = in(reg) address,
            byte = in(reg) usize::from(byte), options(nostack, preserves_flags));
        #[cfg(target_arch = "loongarch64")]
        core::arch::asm!("st.b {byte}, {address}, 0", address = in(reg) address,
            byte = in(reg) usize::from(byte), options(nostack, preserves_flags));
        #[cfg(target_arch = "arm")]
        core::arch::asm!("strb {byte}, [{address}]", address = in(reg) address,
            byte = in(reg) u32::from(byte), options(nostack, preserves_flags));
    }
}

read_once!(
    read_u32,
    u32,
    "ldr {value:w}, [{base}, #{offset}]",
    "mov {value:e}, dword ptr [{field}]",
    reg,
    "lwu {value}, 0({field})",
    "ld.wu {value}, {field}, 0",
    "ldr {value}, [{field}]"
);

#[cfg(target_pointer_width = "64")]
read_once!(
    read_u64,
    u64,
    "ldr {value}, [{base}, #{offset}]",
    "mov {value}, qword ptr [{field}]",
    reg,
    "ld {value}, 0({field})",
    "ld.d {value}, {field}, 0",
    ""
);

/// Samples an `unsigned long` from C.
///
/// # Safety
/// The same requirements as [`read_u32`] apply, using the native word width.
#[inline(always)]
pub unsafe fn read_word<const OFFSET: usize>(base: *const u8) -> usize {
    // SAFETY: The caller guarantees a valid, naturally aligned native word.
    unsafe {
        #[cfg(target_pointer_width = "64")]
        return read_u64::<OFFSET>(base) as usize;
        #[cfg(target_pointer_width = "32")]
        return read_u32::<OFFSET>(base) as usize;
    }
}

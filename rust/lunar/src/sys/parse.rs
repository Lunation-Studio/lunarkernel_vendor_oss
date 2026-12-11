// SPDX-License-Identifier: GPL-2.0

//! Safe, fixed-prototype wrappers retaining the kernel C parsers' semantics.

use crate::bindings;
use core::ffi::CStr;
use kernel::{
    alloc::KVec,
    error::code::EINVAL,
    error::to_result,
    prelude::*, //
};

fn radix(base: u32) -> Result {
    if base == 0 || (2..=16).contains(&base) {
        Ok(())
    } else {
        Err(EINVAL)
    }
}

/// Parses a decimal unsigned integer from a standard C string.
#[inline]
pub fn decimal_uint(input: &core::ffi::CStr) -> Result<u32> {
    let mut value = 0;
    // SAFETY: input is terminated and the output is an exclusive unsigned int.
    to_result(unsafe { bindings::kstrtouint(input.as_ptr().cast(), 10, &mut value) })?;
    Ok(value)
}

/// Parses a decimal signed integer from a standard C string.
#[inline]
pub fn decimal_int(input: &core::ffi::CStr) -> Result<i32> {
    let mut value = 0;
    // SAFETY: input is terminated and the output is an exclusive int.
    to_result(unsafe { bindings::kstrtoint(input.as_ptr().cast(), 10, &mut value) })?;
    Ok(value)
}

/// Parses a standard C string using the kernel's boolean conventions.
#[inline]
pub fn boolean(input: &core::ffi::CStr) -> Result<bool> {
    let mut value = false;
    // SAFETY: input is terminated and the output is an exclusive C bool.
    to_result(unsafe { bindings::kstrtobool(input.as_ptr().cast(), &mut value) })?;
    Ok(value)
}

/// Parses with `kstrtoull`, preserving base detection, newline and error handling.
pub fn kstrtou64(input: &CStr, base: u32) -> Result<u64> {
    radix(base)?;
    let mut value = 0;
    // SAFETY: input is terminated; value is an exclusive unsigned long long output.
    to_result(unsafe { bindings::kstrtoull(input.as_ptr().cast(), base, &mut value) })?;
    Ok(value)
}

/// Parses a C unsigned int with the kernel's `kstrtouint`.
pub fn kstrtouint(input: &CStr, base: u32) -> Result<u32> {
    radix(base)?;
    let mut value = 0;
    // SAFETY: input is terminated; value has exactly the C output type.
    to_result(unsafe { bindings::kstrtouint(input.as_ptr().cast(), base, &mut value) })?;
    Ok(value)
}

/// Parses a C int with the kernel's `kstrtoint`.
pub fn kstrtoint(input: &CStr, base: u32) -> Result<i32> {
    radix(base)?;
    let mut value = 0;
    // SAFETY: input is terminated; value has exactly the C output type.
    to_result(unsafe { bindings::kstrtoint(input.as_ptr().cast(), base, &mut value) })?;
    Ok(value)
}

/// Trims a terminated, exclusively writable buffer using C `strim`.
///
/// Embedded NUL ends the input, as in C. The returned borrow prevents mutation
/// of the backing buffer until the string is no longer used. Missing NUL is EINVAL.
pub fn strim(bytes: &mut [u8]) -> Result<&CStr> {
    if !bytes.contains(&0) {
        return Err(EINVAL);
    }
    // SAFETY: bytes is exclusive, writable and contains a terminator; strim returns
    // an address inside it and does not extend the input's lifetime.
    let ptr = unsafe { bindings::strim(bytes.as_mut_ptr().cast()) };
    // SAFETY: strim preserves a terminated suffix of the exclusively borrowed buffer.
    Ok(unsafe { CStr::from_ptr(ptr.cast()) })
}

/// Finds a C substring and borrows the haystack's terminated suffix.
pub fn strstr<'a>(haystack: &'a CStr, needle: &CStr) -> Option<&'a CStr> {
    // SAFETY: both strings remain readable and terminated during this synchronous search.
    let ptr = unsafe { bindings::strstr(haystack.as_ptr().cast(), needle.as_ptr().cast()) };
    if ptr.is_null() {
        None
    } else {
        // SAFETY: a successful strstr points within haystack, through its original terminator.
        Some(unsafe { CStr::from_ptr(ptr.cast()) })
    }
}

/// Skips the leading white space of a C string, as C `skip_spaces()` does.
///
/// White space is the kernel's `isspace()`: `' '`, `'\t'`, `'\n'`, `'\v'`, `'\f'`, `'\r'` and
/// also `0xa0`, which the kernel's character table marks as a space.
///
/// ```ignore
/// // C: ret = kstrtouint(skip_spaces(buf), 0, &v);
/// let v = lunar::parse::kstrtouint(lunar::parse::skip_spaces(input), 0)?;
/// ```
pub fn skip_spaces(input: &CStr) -> &CStr {
    // SAFETY: input is terminated; skip_spaces() only reads it and returns a pointer into it,
    // at its terminator at the latest, so the suffix lives as long as the input.
    unsafe { CStr::from_ptr(bindings::skip_spaces(input.as_ptr().cast()).cast()) }
}

/// Borrows a suffix at a byte offset, rejecting offsets after the terminator.
pub fn suffix(input: &CStr, offset: usize) -> Result<&CStr> {
    let bytes = input.to_bytes_with_nul();
    if offset >= bytes.len() {
        return Err(EINVAL);
    }
    // SAFETY: the checked suffix remains inside input and includes its terminating NUL.
    Ok(unsafe { CStr::from_ptr(input.as_ptr().add(offset)) })
}

/// Runs exactly `sscanf(input, "%d", value)`, including C's overflow behavior.
pub fn sscanf_i32(input: &CStr, value: &mut i32) -> i32 {
    // SAFETY: the fixed conversion receives one exclusive C int output.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"%d".as_ptr().cast(),
            value as *mut i32,
        )
    }
}

/// Runs exactly `sscanf(input, "%d ", value)`, including trailing whitespace.
pub fn sscanf_i32_space(input: &CStr, value: &mut i32) -> i32 {
    // SAFETY: the fixed conversion receives one exclusive C int output.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"%d ".as_ptr().cast(),
            value as *mut i32,
        )
    }
}

/// Runs exactly six space-separated `%d` conversions; untouched outputs retain their values.
pub fn sscanf_i32_six(input: &CStr, values: &mut [i32; 6]) -> i32 {
    let [a, b, c, d, e, f] = values;
    // SAFETY: the fixed format receives six distinct, exclusive C int outputs.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"%d %d %d %d %d %d".as_ptr().cast(),
            a as *mut i32,
            b as *mut i32,
            c as *mut i32,
            d as *mut i32,
            e as *mut i32,
            f as *mut i32,
        )
    }
}

/// Formats `prefix`, a decimal C int, and newline with C `scnprintf("%s%d\n")`.
///
/// Returns bytes stored, excluding NUL; output is truncated to `buf.len() - 1`.
/// The prefix is data, so percent signs in it are never interpreted as conversions.
pub fn scnprintf_i32_line(buf: &mut [u8], prefix: &CStr, value: i32) -> usize {
    // SAFETY: the size describes exclusive output storage; the fixed %s/%d arguments
    // have the exact promoted C types. A zero size does not dereference the buffer.
    unsafe {
        bindings::scnprintf(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%s%d\n".as_ptr().cast(),
            prefix.as_ptr().cast::<crate::ffi::c_char>(),
            value,
        ) as usize
    }
}

/// Owned, bounded C input. Embedded NUL ends parsing/string stores as in the C sysfs ABI.
pub struct Input(KVec<u8>);

impl Input {
    /// Copies exact write bytes and appends a terminator, without reading beyond the slice.
    pub fn new(input: &[u8]) -> Result<Self> {
        let mut bytes = KVec::with_capacity(input.len().checked_add(1).ok_or(EINVAL)?, GFP_KERNEL)?;
        bytes.extend_from_slice(input, GFP_KERNEL)?;
        bytes.push(0, GFP_KERNEL)?;
        Ok(Self(bytes))
    }

    /// Borrows bytes preceding the first NUL.
    pub fn bytes(&self) -> &[u8] {
        &self.0[..self.0.iter().position(|&byte| byte == 0).unwrap_or(0)]
    }

    /// Borrows the first terminated C string.
    pub fn cstr(&self) -> &CStr {
        let n = self.bytes().len();
        // SAFETY: new always appends NUL and bytes stops at the first one, including empty input.
        unsafe { CStr::from_bytes_with_nul_unchecked(&self.0[..=n]) }
    }
}

/// The kernel's simple_strtol(base=10), including wrapping and prefix parsing.
pub fn simple_long(input: &CStr) -> crate::ffi::c_long {
    // SAFETY: terminated input; NULL end pointer is explicitly supported by simple_strtol.
    unsafe { bindings::simple_strtol(input.as_ptr().cast(), core::ptr::null_mut(), 10) }
}

/// Exact `sscanf("cpu%u %u")`, retaining C matching and overflow behavior.
pub fn sscanf_cpu_frequency(input: &CStr, cpu: &mut u32, frequency: &mut u32) -> i32 {
    // SAFETY: fixed format with two distinct exclusive unsigned-int outputs.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"cpu%u %u".as_ptr().cast(),
            cpu as *mut u32,
            frequency as *mut u32,
        )
    }
}

/// Matches bounded `sscanf("%63s %63s %lu")` into initialized 64-byte tokens.
pub fn sscanf_xpu(
    input: &CStr,
    zone: &mut [u8; 64],
    device: &mut [u8; 64],
    level: &mut crate::ffi::c_ulong,
) -> i32 {
    // SAFETY: both bounded conversions include their terminator; level is an exclusive C ulong.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"%63s %63s %lu".as_ptr().cast(),
            zone.as_mut_ptr(),
            device.as_mut_ptr(),
            level as *mut crate::ffi::c_ulong,
        )
    }
}

/// Exact five comma-separated unsigned-int conversions.
pub fn sscanf_u32_five(input: &CStr, values: &mut [u32; 5]) -> i32 {
    let [a, b, c, d, e] = values;
    // SAFETY: fixed format receives five independent, exclusive unsigned-int outputs.
    unsafe {
        bindings::sscanf(
            input.as_ptr().cast(),
            c"%u,%u,%u,%u,%u".as_ptr().cast(),
            a as *mut u32,
            b as *mut u32,
            c as *mut u32,
            d as *mut u32,
            e as *mut u32,
        )
    }
}

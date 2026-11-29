// SPDX-License-Identifier: GPL-2.0

//! Static sysctl tables backed by the kernel's proc handlers.
//!
//! `Table::register` owns registration until drop, which drains active handlers. Entries,
//! names, values and bounds have static addresses; a table can only be registered once at
//! a time. The table is an exact array of the kernel's bindgen `ctl_table`, without a sentinel.
//! Custom handlers receive a scoped request and may delegate parsing to the kernel.

use crate::bindings;
use crate::ffi::c_void;
use crate::module_param::Scalar;
use core::cell::UnsafeCell;
use core::fmt;
use core::marker::PhantomData;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;
use kernel::prelude::*;
use kernel::str::{
    CStr,
    CString, //
};

/// Applies `proc_dointvec_minmax` to a copy of a C entry, capped to `max_bytes`.
///
/// # Safety
/// The table, buffer, length and position must satisfy the kernel handler's requirements.
/// The proc sysctl core supplies an exclusive kernel buffer, length and position.
/// The caller must pass a byte limit representable as a nonnegative C `int`.
#[inline]
pub unsafe fn capped_intvec_minmax(
    table: *const bindings::ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
    max_bytes: usize,
) -> i32 {
    // SAFETY: The caller provides an initialized C table and live parser arguments. The
    // parser borrows the capped copy for the duration of this call, preserving its bounds.
    unsafe {
        let mut local = table.read();
        local.maxlen = (local.maxlen as usize).min(max_bytes) as i32;
        bindings::proc_dointvec_minmax(&local, write, buffer, len, pos)
    }
}

/// Scalar storage shared with C sysctl handlers. Reads/writes use C READ_ONCE/WRITE_ONCE.
#[repr(transparent)]
pub struct Value<T: Scalar>(UnsafeCell<T>);

// SAFETY: the only access to the interior is through the scalar's C shared-access helpers.
unsafe impl<T: Scalar> Sync for Value<T> {}

impl<T: Scalar> Value<T> {
    /// Creates permanently addressed scalar storage when placed in a static.
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    /// Samples the current value, without serializing concurrent sysctl writes.
    pub fn get(&self) -> T {
        // SAFETY: the cell retains initialized, aligned storage of T.
        unsafe { T::read(self.0.get()) }
    }

    /// Stores a value without a read-modify-write operation.
    pub fn set(&self, value: T) {
        // SAFETY: the cell owns writable, aligned storage of T.
        unsafe { T::write(self.0.get(), value) }
    }

    /// Borrows an existing C scalar, for example an exported data symbol.
    ///
    /// # Safety
    /// `ptr` must remain live, aligned, initialized and writable for the returned lifetime.
    /// All other access must permit shared C READ_ONCE/WRITE_ONCE access of exactly T.
    pub const unsafe fn from_raw<'a>(ptr: *const T) -> &'a Self {
        // SAFETY: the caller establishes storage lifetime/type; Value is transparent over T.
        unsafe { &*ptr.cast() }
    }
}

/// A sysctl bound, including the kernel's shared `sysctl_vals` constants.
#[derive(Clone, Copy)]
pub enum Bound<T: 'static> {
    /// SYSCTL_ZERO.
    Zero,
    /// SYSCTL_ONE.
    One,
    /// SYSCTL_INT_MAX.
    IntMax,
    /// A permanently addressed bound of the entry's exact scalar type.
    Value(&'static T),
}

impl<T> Bound<T> {
    /// The stable C pointer for an entry that uses this bound.
    #[inline]
    pub const fn as_raw(self) -> *mut c_void {
        self.as_ptr()
    }

    const fn optional(value: Option<Self>) -> *mut c_void {
        match value {
            Some(value) => value.as_ptr(),
            None => core::ptr::null_mut(),
        }
    }

    const fn as_ptr(self) -> *mut c_void {
        let index = match self {
            Self::Zero => 0,
            Self::One => 1,
            Self::IntMax => 9,
            Self::Value(value) => return (value as *const T).cast_mut().cast(),
        };
        core::ptr::addr_of!(bindings::sysctl_vals)
            .cast::<i32>()
            .wrapping_add(index)
            .cast_mut()
            .cast()
    }
}

/// A C-compatible handler slot with the kernel's `proc_handler` kCFI type.
pub type ProcHandler = bindings::proc_handler;

#[path = "sysctl_request.rs"]
mod request;

pub use request::{
    Parser,
    Request, //
};

/// One immutable ctl_table entry. No Rust metadata is interleaved with the C table.
#[repr(transparent)]
pub struct Entry(bindings::ctl_table);

// SAFETY: C leaves the entries immutable. Constructors ensure that their handler and the
// pointed-to storage support the sysctl core's concurrent accesses.
unsafe impl Sync for Entry {}

impl Entry {
    /// Adopts an existing C handler and its data and bounds, without changing any field.
    ///
    /// # Safety
    /// The pointers, sizes, permissions and handler must satisfy the C sysctl contract for
    /// every read and write, including concurrent calls. All referenced storage must remain
    /// live until unregister completes. The handler must use the C `proc_handler` ABI.
    #[inline]
    pub const unsafe fn from_raw(entry: bindings::ctl_table) -> Self {
        Self(entry)
    }

    #[inline]
    const fn with_data(
        name: &'static CStr,
        data: *mut c_void,
        bytes: usize,
        mode: u16,
        handler: ProcHandler,
        min: *mut c_void,
        max: *mut c_void,
    ) -> Self {
        assert!(bytes <= i32::MAX as usize);
        Self(bindings::ctl_table {
            procname: crate::compat::sysctl_name(name),
            data,
            maxlen: bytes as i32,
            mode,
            proc_handler: handler,
            poll: core::ptr::null_mut(),
            extra1: min,
            extra2: max,
        })
    }

    const fn scalar<T: Scalar>(
        name: &'static CStr,
        value: &'static Value<T>,
        mode: u16,
        handler: ProcHandler,
        min: *mut c_void,
        max: *mut c_void,
    ) -> Self {
        Self::with_data(
            name,
            value.0.get().cast(),
            size_of::<T>(),
            mode,
            handler,
            min,
            max,
        )
    }

    /// An unsigned int parsed by proc_douintvec_minmax.
    #[cfg_attr(lunar_sysctl_inline, inline)]
    pub const fn uint(
        name: &'static CStr,
        value: &'static Value<u32>,
        mode: u16,
        min: Bound<u32>,
        max: Bound<u32>,
    ) -> Self {
        Self::scalar(
            name,
            value,
            mode,
            Some(bindings::proc_douintvec_minmax),
            min.as_ptr(),
            max.as_ptr(),
        )
    }

    /// An int parsed by proc_dointvec, without range constraints.
    #[inline]
    pub const fn int(name: &'static CStr, value: &'static Value<i32>, mode: u16) -> Self {
        Self::scalar(
            name,
            value,
            mode,
            Some(bindings::proc_dointvec),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    }

    /// An int parsed by proc_dointvec_minmax.
    #[cfg_attr(lunar_sysctl_inline, inline)]
    pub const fn int_minmax(
        name: &'static CStr,
        value: &'static Value<i32>,
        mode: u16,
        min: Bound<i32>,
        max: Bound<i32>,
    ) -> Self {
        Self::scalar(
            name,
            value,
            mode,
            Some(bindings::proc_dointvec_minmax),
            min.as_ptr(),
            max.as_ptr(),
        )
    }

    /// An int array parsed by the kernel's vector handler, with optional bounds.
    pub const fn int_array<const N: usize>(
        name: &'static CStr,
        value: &'static Array<i32, N>,
        mode: u16,
        min: Option<Bound<i32>>,
        max: Option<Bound<i32>>,
    ) -> Self {
        Self::with_data(
            name,
            value.0.get().cast(),
            size_of::<[i32; N]>(),
            mode,
            Some(bindings::proc_dointvec_minmax),
            Bound::optional(min),
            Bound::optional(max),
        )
    }

    /// A u32 array. Writes replace the entire array with N whitespace-separated decimal
    /// values at offset zero. The kernel's stock unsigned-int handler only accepts scalars.
    pub const fn uint_array<const N: usize>(
        name: &'static CStr,
        value: &'static Array<u32, N>,
        mode: u16,
        min: Option<Bound<u32>>,
        max: Option<Bound<u32>>,
    ) -> Self {
        Self::with_data(
            name,
            value.0.get().cast(),
            size_of::<[u32; N]>(),
            mode,
            Some(handle_uint_array::<N>),
            Bound::optional(min),
            Bound::optional(max),
        )
    }

    /// A byte string parsed by `proc_dostring`, with capacity N including the final NUL.
    pub const fn string<const N: usize>(
        name: &'static CStr,
        value: &'static StringValue<N>,
        mode: u16,
    ) -> Self {
        Self::with_data(
            name,
            value.0.get().cast(),
            N,
            mode,
            Some(bindings::proc_dostring),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    }

    /// An unsigned int whose handler is safe Rust code. Its C trampoline has proc_handler ABI.
    pub const fn custom_uint<H: UintHandler>(
        name: &'static CStr,
        value: &'static Value<u32>,
        mode: u16,
        min: Bound<u32>,
        max: Bound<u32>,
    ) -> Self {
        Self::scalar(
            name,
            value,
            mode,
            Some(handle::<H>),
            min.as_ptr(),
            max.as_ptr(),
        )
    }
}

/// A safe, statically dispatched custom unsigned-int handler.
pub trait UintHandler {
    /// Return the kernel errno (zero on success); no reference may escape this request.
    fn handle(request: &mut UintRequest<'_>) -> i32;
}

/// A single invocation: direction, scalar data, buffer, length and file position.
pub struct UintRequest<'a> {
    table: *const bindings::ctl_table,
    write: i32,
    buffer: *mut c_void,
    capacity: usize,
    len: &'a mut usize,
    pos: &'a mut i64,
    _scope: PhantomData<&'a mut [u8]>,
}

impl UintRequest<'_> {
    /// True for a write; false for a read.
    #[inline]
    pub fn is_write(&self) -> bool {
        self.write != 0
    }

    /// Shared scalar storage associated with this entry.
    #[inline]
    pub fn data(&self) -> &Value<u32> {
        // SAFETY: custom_uint establishes initialized u32 Value storage for this callback.
        unsafe { Value::from_raw((*self.table).data.cast()) }
    }

    /// The bounded kernel copy of the userspace buffer, valid only during this callback.
    #[inline]
    pub fn buffer(&mut self) -> &mut [u8] {
        // SAFETY: proc_sys_call_handler supplies exclusive storage of the initial length;
        // this reborrow cannot overlap a parser invocation or outlive the callback.
        unsafe { core::slice::from_raw_parts_mut(self.buffer.cast(), self.capacity) }
    }

    /// Current number of bytes consumed/produced.
    #[inline]
    pub fn len(&self) -> usize {
        *self.len
    }

    /// Changes the number of bytes consumed/produced, checked against the original buffer.
    #[inline]
    pub fn set_len(&mut self, len: usize) -> Result {
        if len > self.capacity {
            return Err(EINVAL);
        }
        *self.len = len;
        Ok(())
    }

    /// Current sysctl file position.
    #[inline]
    pub fn position(&mut self) -> &mut i64 {
        self.pos
    }

    /// Applies the kernel's unsigned parser, preserving its errno/length/position behavior.
    #[cfg_attr(lunar_sysctl_inline, inline)]
    pub fn uint_minmax(&mut self) -> i32 {
        // SAFETY: the request retains the exact valid C table/buffer/length/position tuple.
        unsafe {
            bindings::proc_douintvec_minmax(self.table, self.write, self.buffer, self.len, self.pos)
        }
    }
}

unsafe extern "C" fn handle<H: UintHandler>(
    table: *const bindings::ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
) -> i32 {
    // SAFETY: only custom_uint installs this trampoline. The sysctl core retains its table,
    // scalar and exclusive kernel buffer/length/position until the handler returns.
    let mut request = unsafe {
        UintRequest {
            table,
            write,
            buffer,
            capacity: *len,
            len: &mut *len,
            pos: &mut *pos,
            _scope: PhantomData,
        }
    };
    H::handle(&mut request)
}

struct ArrayOutput<'a> {
    buffer: &'a mut [u8],
    used: usize,
}

impl fmt::Write for ArrayOutput<'_> {
    #[inline]
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let count = (self.buffer.len() - self.used).min(text.len());
        self.buffer[self.used..self.used + count].copy_from_slice(&text.as_bytes()[..count]);
        self.used += count;
        Ok(())
    }
}

unsafe extern "C" fn handle_uint_array<const N: usize>(
    table: *const bindings::ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
) -> i32 {
    use fmt::Write;

    // SAFETY: Only uint_array installs this function with N live u32 cells, immutable
    // u32 bounds, and the sysctl core's exclusive buffer and cursor for this invocation.
    unsafe {
        let table = &*table;
        let values = table.data.cast::<u32>();
        let len = &mut *len;
        let pos = &mut *pos;
        if *len == 0 || (write == 0 && *pos != 0) {
            *len = 0;
            return 0;
        }
        let buffer = core::slice::from_raw_parts_mut(buffer.cast::<u8>(), *len);
        if write != 0 {
            if *pos != 0 {
                return EINVAL.to_errno();
            }
            let Ok(text) = core::str::from_utf8(buffer) else {
                return EINVAL.to_errno();
            };
            let min = table.extra1.cast::<u32>().as_ref().copied().unwrap_or(0);
            let max = table
                .extra2
                .cast::<u32>()
                .as_ref()
                .copied()
                .unwrap_or(u32::MAX);
            let tokens = text.split_ascii_whitespace();
            let parsed = tokens.map(str::parse::<u32>);
            if parsed.clone().count() != N
                || !parsed
                    .clone()
                    .all(|value| value.is_ok_and(|value| (min..=max).contains(&value)))
            {
                return EINVAL.to_errno();
            }
            for (index, value) in parsed.filter_map(core::result::Result::ok).enumerate() {
                u32::write(values.add(index), value);
            }
        } else {
            let mut output = ArrayOutput { buffer, used: 0 };
            for index in 0..N {
                let value = u32::read(values.add(index));
                let separator = if index + 1 == N { '\n' } else { '\t' };
                let _ = write!(output, "{value}{separator}");
                if output.used == output.buffer.len() {
                    break;
                }
            }
            *len = output.used;
        }
        *pos = pos.saturating_add(i64::try_from(*len).unwrap_or(i64::MAX));
    }
    0
}

/// A static array with exactly N ctl_table entries and a single-registration guard.
pub struct Table<const N: usize> {
    entries: [Entry; N],
    registered: AtomicBool,
}

impl<const N: usize> Table<N> {
    /// Creates a static table; register_sysctl_sz does not require a sentinel.
    pub const fn new(entries: [Entry; N]) -> Self {
        Self {
            entries,
            registered: AtomicBool::new(false),
        }
    }

    /// Registers this directory. Drop the result before the defining module is unloaded.
    pub fn register(&'static self, path: &CStr) -> Result<Registration<N>> {
        if self.registered.swap(true, Ordering::AcqRel) {
            return Err(EBUSY);
        }
        // SAFETY: Entry is transparent over bindgen ctl_table. Every pointer is static, N
        // is the exact array length, and the atomic guard prevents duplicate registrations.
        let header = unsafe {
            crate::compat::register_sysctl(path.as_char_ptr(), self.entries.as_ptr().cast(), N)
        };
        if header.is_null() {
            self.registered.store(false, Ordering::Release);
            return Err(ENOMEM);
        }
        Ok(Registration {
            table: self,
            header,
        })
    }

    /// Registers `/proc/sys/lunar/<subsystem>/<feature>` with two nonempty components.
    pub fn register_lunar(
        &'static self,
        subsystem: &CStr,
        feature: &CStr,
    ) -> Result<Registration<N>> {
        #[inline]
        fn component(name: &CStr) -> Result<&str> {
            let name = name.to_str().map_err(|_| EINVAL)?;
            if name.is_empty() || name == "." || name == ".." || name.contains('/') {
                return Err(EINVAL);
            }
            Ok(name)
        }

        let subsystem = component(subsystem)?;
        let feature = component(feature)?;
        let path = CString::try_from_fmt(format_args!("lunar/{subsystem}/{feature}"))?;
        self.register(&path)
    }
}

/// Owns a sysctl directory; unregister drains all handlers before releasing the table guard.
pub struct Registration<const N: usize> {
    table: &'static Table<N>,
    header: *mut bindings::ctl_table_header,
}

impl<const N: usize> Registration<N> {
    /// Borrows the registration's C header for optional kernel bookkeeping.
    pub fn as_raw(&self) -> *mut bindings::ctl_table_header {
        self.header
    }
}

// SAFETY: the sysctl core supports unregister from any process context; ownership is unique.
unsafe impl<const N: usize> Send for Registration<N> {}

// SAFETY: shared references expose no header operations; unregister requires owned drop.
unsafe impl<const N: usize> Sync for Registration<N> {}

impl<const N: usize> Drop for Registration<N> {
    fn drop(&mut self) {
        // SAFETY: this unique registration owns the live header; unregister waits for handlers.
        unsafe { bindings::unregister_sysctl_table(self.header) };
        self.table.registered.store(false, Ordering::Release);
    }
}

/// Fixed-size storage for a numeric array.
#[repr(transparent)]
pub struct Array<T, const N: usize>(UnsafeCell<[T; N]>);

// SAFETY: Entry constructors restrict access to appropriately typed proc handlers.
unsafe impl<T: Send, const N: usize> Sync for Array<T, N> {}

impl<T, const N: usize> Array<T, N> {
    /// Creates storage for a table entry. Store it in a static to register it.
    pub const fn new(values: [T; N]) -> Self {
        Self(UnsafeCell::new(values))
    }
}

/// Fixed-size storage for a NUL-terminated string parsed by `proc_dostring`.
pub struct StringValue<const N: usize>(UnsafeCell<[u8; N]>);

// SAFETY: Entries use only the string handler's shared C access to this storage.
unsafe impl<const N: usize> Sync for StringValue<N> {}

impl<const N: usize> StringValue<N> {
    /// Creates storage from a buffer whose last byte must be NUL.
    pub const fn new(value: [u8; N]) -> Self {
        assert!(N > 0 && value[N - 1] == 0);
        Self(UnsafeCell::new(value))
    }
}

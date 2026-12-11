// SPDX-License-Identifier: GPL-2.0
//! Source-declared trace events, with the disabled static-key branch in Rust.
use crate::bindings;
use crate::cpumask::Cpumask;
use crate::ffi::c_char;
use core::ffi::CStr;

mod sealed {
    pub trait Sealed {}
}

/// Values generated trace C can copy synchronously, without retaining pointers.
///
/// # Safety
/// The representation must match the generated C prototype. Pointed-to data stays
/// initialized and readable until the synchronous trace call returns.
#[doc(hidden)]
pub unsafe trait Argument: sealed::Sealed {
    /// C boundary representation.
    type Raw;

    /// Rejects fixed char arrays lacking a NUL terminator before C can print them.
    fn valid(&self) -> bool {
        true
    }

    /// Borrows the representation for one synchronous call.
    fn raw(&self) -> Self::Raw;
}

macro_rules! scalars {
    ($($ty:ty),*) => {$(
        impl sealed::Sealed for $ty {}
        // SAFETY: these scalar representations exactly match the C whitelist.
        unsafe impl Argument for $ty {
            type Raw = Self;
            fn raw(&self) -> Self { *self }
        }
    )*};
}

scalars!(bool, i8, u8, i16, u16, i32, u32, i64, u64, isize, usize);

impl<const N: usize> sealed::Sealed for &[u8; N] {}

// SAFETY: the array borrow retains N initialized bytes during the synchronous copy.
unsafe impl<const N: usize> Argument for &[u8; N] {
    type Raw = *const c_char;

    fn valid(&self) -> bool {
        self.contains(&0)
    }

    fn raw(&self) -> Self::Raw {
        self.as_ptr().cast()
    }
}

macro_rules! arrays {
    ($($ty:ty),*) => {$(
        impl<const N: usize> sealed::Sealed for &[$ty; N] {}
        // SAFETY: the array borrow retains N initialized elements during the synchronous
        // copy of `sizeof(__entry->field)` bytes, which the build sizes from the same N.
        unsafe impl<const N: usize> Argument for &[$ty; N] {
            type Raw = *const $ty;
            fn raw(&self) -> Self::Raw { self.as_ptr() }
        }
    )*};
}

arrays!(i16, u16, i32, u32, i64, u64, isize, usize);

impl sealed::Sealed for &Cpumask {}

// SAFETY: the borrow retains a valid cpumask, whose first word the generated C reads
// (`cpumask_bits(mask)[0]`) during the synchronous call.
unsafe impl Argument for &Cpumask {
    type Raw = *const bindings::cpumask;

    fn raw(&self) -> Self::Raw {
        self.as_raw().cast_const()
    }
}

impl sealed::Sealed for Option<&Cpumask> {}

// SAFETY: None passes NULL, which the generated C tests before it reads the first word.
unsafe impl Argument for Option<&Cpumask> {
    type Raw = *const bindings::cpumask;

    fn raw(&self) -> Self::Raw {
        self.map_or(core::ptr::null(), |mask| mask.as_raw().cast_const())
    }
}

impl sealed::Sealed for &CStr {}

// SAFETY: CStr retains a readable NUL-terminated string during the __string copy.
unsafe impl Argument for &CStr {
    type Raw = *const c_char;

    fn raw(&self) -> Self::Raw {
        self.as_ptr().cast()
    }
}

/// Identity and bounded readers for a C pointee used by trace events.
///
/// # Safety
/// `C_TYPE` is the exact C struct tag for this Rust layout. Each reader names
/// only initialized, readable members/paths, with the C layout and lifetime
/// guaranteed by every pointer constructor. Generated C additionally type-checks
/// the paths on the real struct. Implement this only at the audited FFI boundary.
pub unsafe trait Pointee {
    /// Unqualified C spelling, including `struct` and the pointer star.
    const C_TYPE: &'static str;
    /// The same type with its pointee qualified const.
    const CONST_C_TYPE: &'static str;
    /// Allowed `member:field`, `bits[:field]`, or `nullable:field:leaf` readers.
    const READERS: &'static [&'static str];
    /// `nullable:<leaf>` readers for an `Option` of a pointer adapter, which passes `None` as
    /// NULL; each leaf is initialized and readable whenever the pointer is non-NULL.
    const NULLABLE_READERS: &'static [&'static str] = &[];
}

// SAFETY: bindgen's task layout is the real C task_struct. Constructors must
// retain pid and the cpus_ptr cpumask under the task/rq liveness contract.
unsafe impl Pointee for kernel::bindings::task_struct {
    const C_TYPE: &'static str = "struct task_struct *";
    const CONST_C_TYPE: &'static str = "const struct task_struct *";
    const READERS: &'static [&'static str] = &["member:pid", "bits:cpus_ptr"];
    const NULLABLE_READERS: &'static [&'static str] = &["nullable:pid"];
}

/// Task pointee identity for trace declarations.
pub use crate::bindings::task_struct as TaskPointee;

// SAFETY: bindgen's cpumask has the real C bits layout. Constructors retain at
// least the first initialized word, for one synchronous trace invocation.
unsafe impl Pointee for kernel::bindings::cpumask {
    const C_TYPE: &'static str = "struct cpumask *";
    const CONST_C_TYPE: &'static str = "const struct cpumask *";
    const READERS: &'static [&'static str] = &["bits"];
}

/// Sealed pointer adapters bind C identity, const qualification and readers.
#[doc(hidden)]
pub trait PointerArgument: Argument {
    /// Exact qualified C prototype type.
    const C_TYPE: &'static str;
    /// Bounded readers delegated from the unsafe pointee implementation.
    const READERS: &'static [&'static str];
}

/// Const equality uses bytes so Rust and generated C spellings must agree.
#[doc(hidden)]
#[inline(always)]
pub const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Checks each emitted reader against the adapter's audited contract.
#[doc(hidden)]
pub const fn check_reader<T: PointerArgument>(reader: &str) {
    let mut i = 0;
    while i < T::READERS.len() {
        if same_text(T::READERS[i], reader) {
            return;
        }
        i += 1;
    }
    panic!("trace reader is not authorized by the pointee contract");
}

macro_rules! pointers {
    ($name:ident, $qual:tt, $c_type:ident, $null:ident) => {
        /// A C address retained for one synchronous generated trace invocation.
        pub struct $name<'a, T: Pointee> {
            address: *$qual T,
            _borrow: core::marker::PhantomData<&'a T>,
        }
        impl<T: Pointee> $name<'_, T> {
            /// Wraps a pointer for the bounded readers of this pointee.
            ///
            /// # Safety
            /// Every path in `T::READERS`, and every leaf in `T::NULLABLE_READERS`
            /// (which `Some` of this pointer authorizes), must remain initialized
            /// and readable during the synchronous emit. The caller owns the
            /// original C lock and liveness contracts. No generated reader retains
            /// the pointer.
            pub unsafe fn new(address: *$qual T) -> Self {
                Self { address, _borrow: core::marker::PhantomData }
            }
        }
        impl<T: Pointee> sealed::Sealed for $name<'_, T> {}
        impl<T: Pointee> PointerArgument for $name<'_, T> {
            const C_TYPE: &'static str = T::$c_type;
            const READERS: &'static [&'static str] = T::READERS;
        }
        // SAFETY: construction proves all bounded readers and their lifetime;
        // C identity and qualification are independently checked in the macro.
        unsafe impl<T: Pointee> Argument for $name<'_, T> {
            type Raw = *$qual T;
            fn raw(&self) -> Self::Raw { self.address }
        }
        impl<T: Pointee> sealed::Sealed for Option<$name<'_, T>> {}
        impl<T: Pointee> PointerArgument for Option<$name<'_, T>> {
            const C_TYPE: &'static str = T::$c_type;
            const READERS: &'static [&'static str] = T::NULLABLE_READERS;
        }
        // SAFETY: None passes NULL, which only the nullable:<leaf> readers of T::NULLABLE_READERS
        // accept; for Some, the constructor's proof covers T::NULLABLE_READERS.
        unsafe impl<T: Pointee> Argument for Option<$name<'_, T>> {
            type Raw = *$qual T;
            fn raw(&self) -> Self::Raw {
                self.as_ref().map_or(core::ptr::$null(), |p| p.address)
            }
        }
    };
}

pointers!(Pointer, mut, C_TYPE, null_mut);

pointers!(ConstPointer, const, CONST_C_TYPE, null);

impl<'a, T: Pointee> Pointer<'a, T> {
    /// Adds const qualification while retaining the same reader proof and borrow.
    pub fn into_const(self) -> ConstPointer<'a, T> {
        ConstPointer {
            address: self.address,
            _borrow: core::marker::PhantomData,
        }
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __trace_event {
    ($name:ident; $($arg:ident: ($ty:ty) $(=> $c_ty:literal)?),* $(,)?) => {
        ::kernel::macros::paste! {
            // Kernel bindgen structures may contain empty opaque types;
            // generated prototypes pass those structures only by pointer.
            #[allow(improper_ctypes, reason = "the lint depends on the chosen argument types and kernel bindings")]
            extern "C" {
                #[cfg(CONFIG_TRACEPOINTS)]
                static [<__tracepoint_ $name>]: ::kernel::bindings::tracepoint;
                fn [<rust_do_trace_ $name>]($($arg: <$ty as $crate::trace::Argument>::Raw),*);
            }
            const _: self::__lunar_trace_types::$name = [<rust_do_trace_ $name>];
            $($(const _: () = assert!($crate::trace::same_text(
                <$ty as $crate::trace::PointerArgument>::C_TYPE, $c_ty
            ), "trace pointer C type or const qualification mismatch");)?) *

            #[allow(dead_code, reason = "callers may omit the enabled check and the emitter")]
            pub(crate) mod $name {
                #[cfg(CONFIG_TRACEPOINTS)]
                use super::[<__tracepoint_ $name>];

                /// Whether this event's C static key is enabled.
                #[inline(always)]
                pub(crate) fn enabled() -> bool {
                    #[cfg(CONFIG_TRACEPOINTS)]
                    // SAFETY: generated C defines this real tracepoint in the same
                    // composite module; the kernel macro handles the static key layout.
                    unsafe { ::kernel::jump_label::static_branch_unlikely!(
                        [<__tracepoint_ $name>], ::kernel::bindings::tracepoint, key
                    ) }
                    #[cfg(not(CONFIG_TRACEPOINTS))]
                    { false }
                }
            }

            /// Copies arguments into the event if tracing is enabled.
            #[allow(dead_code, reason = "callers may omit the emitter")]
            #[inline(always)]
            pub(crate) fn $name($($arg: $ty),*) {
                if $name::enabled() $(&& <$ty as $crate::trace::Argument>::valid(&$arg))* {
                    // SAFETY: sealed adapters retain readable input for this
                    // synchronous C invocation; generated ABI assertions match.
                    unsafe { [<rust_do_trace_ $name>]($(
                        <$ty as $crate::trace::Argument>::raw(&$arg)
                    ),*) };
                }
            }
        }
    };
}

/// The backend of [`lunar::c_trace!`](crate::c_trace): runs the caller's `unsafe` block, which
/// ends in the `rust_do_trace_<event>` bridge call, when `CONFIG_LOCKDEP` is set or the static
/// key of the event's tracepoint `$key` (`__tracepoint_<event>`) is enabled, as the original
/// hand-written tests did.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __c_trace {
    ($key:ident; $call:expr) => {{
        #[cfg(CONFIG_TRACEPOINTS)]
        {
            extern "C" {
                // The C trace header defines this tracepoint in the same composite module.
                static $key: $crate::bindings::tracepoint;
            }
            if ::core::cfg!(CONFIG_LOCKDEP)
                // SAFETY: the declaration above names the real C tracepoint of the event; the
                // kernel macro handles the static key layout.
                || unsafe {
                    $crate::jump_label::static_branch_unlikely!(
                        $key,
                        $crate::bindings::tracepoint,
                        key
                    )
                }
            {
                $call
            }
        }
        #[cfg(not(CONFIG_TRACEPOINTS))]
        if false {
            $call
        }
    }};
}

/// Writes one line to the trace buffer, as C `trace_printk()`, with Rust formatting.
///
/// ```ignore
/// lunar::trace_printk!("frame_index = {}, ddr_freq = {} \n", frame, ddr);
/// ```
///
/// The same in C:
///
/// ```c
/// trace_printk("frame_index = %llu, ddr_freq = %llu \n", frame, ddr);
/// ```
///
/// The line reads `<function>: <text>` in the trace, where `<function>` is the symbol of the
/// function that holds the call. Like C, a module or kernel that uses it makes the kernel
/// allocate the `trace_printk()` buffers and print its debug notice when it loads or boots.
/// The text is cut at 255 bytes (C cuts at 1023). It is a debugging aid: it formats the text
/// even when tracing is stopped at run time. Without `CONFIG_TRACING` it only evaluates the
/// arguments, like the empty C function.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! trace_printk {
    ($($arg:tt)+) => {{
        #[cfg(CONFIG_TRACING)]
        {
            // The format pointer, in the section from which the kernel allocates the
            // trace_printk buffers and where a module's loader replaces it with a permanent copy.
            #[used]
            #[link_section = "__trace_printk_fmt"]
            static FORMAT: $crate::trace::PrintkFormat = $crate::trace::PrintkFormat::new();
            let ip: usize;
            #[cfg(target_arch = "aarch64")]
            // SAFETY: reads the address of this instruction, as C `_THIS_IP_`; it touches no
            // memory, stack or flags.
            unsafe {
                ::core::arch::asm!("adr {}, .", out(reg) ip, options(nomem, nostack, preserves_flags));
            }
            #[cfg(not(target_arch = "aarch64"))]
            {
                ip = 0;
            }
            $crate::trace::printk(&FORMAT, ip, ::core::format_args!($($arg)+));
        }
        // Without tracing the kernel has no section for the format, and C trace_printk() is an
        // empty function: only the arguments are evaluated.
        #[cfg(not(CONFIG_TRACING))]
        {
            let _ = ::core::format_args!($($arg)+);
        }
    }};
}

/// The longest text that [`trace_printk!`](crate::trace_printk) writes, in bytes.
#[cfg(CONFIG_TRACING)]
const PRINTK_MAX: usize = 255;

/// The `"%s"` format of a [`trace_printk!`](crate::trace_printk) call, in `__trace_printk_fmt`.
///
/// A module's loader replaces the pointer with a permanent copy of the string, so it is read
/// once per call and never assumed constant.
#[cfg(CONFIG_TRACING)]
#[doc(hidden)]
#[repr(transparent)]
pub struct PrintkFormat(core::cell::UnsafeCell<*const c_char>);

// SAFETY: only the module loader writes the pointer, before any code of the module runs; calls
// read it with a volatile load.
#[cfg(CONFIG_TRACING)]
unsafe impl Sync for PrintkFormat {}

#[cfg(CONFIG_TRACING)]
impl PrintkFormat {
    /// The format of every call: the text is formatted in Rust and copied as one string.
    #[doc(hidden)]
    #[inline]
    pub const fn new() -> Self {
        Self(core::cell::UnsafeCell::new(c"%s".as_ptr().cast()))
    }
}

/// Formats `args` and writes them as one `trace_printk()` line attributed to `ip`, for
/// [`trace_printk!`](crate::trace_printk).
#[cfg(CONFIG_TRACING)]
#[doc(hidden)]
#[inline]
pub fn printk(format: &PrintkFormat, ip: usize, args: core::fmt::Arguments<'_>) {
    struct Text {
        buf: [u8; PRINTK_MAX + 1],
        len: usize,
    }

    impl core::fmt::Write for Text {
        fn write_str(&mut self, text: &str) -> core::fmt::Result {
            let room = PRINTK_MAX - self.len;
            let take = text.len().min(room);
            self.buf[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
            self.len += take;
            Ok(())
        }
    }

    let mut text = Text {
        buf: [0; PRINTK_MAX + 1],
        len: 0,
    };
    let _ = core::fmt::write(&mut text, args);
    // A NUL inside the text ends it early, as it would in C.
    text.buf[text.len] = 0;
    // SAFETY: the loader leaves a valid pointer to "%s" in the format; it is read here, as C
    // trace_printk() reads its format variable.
    let format = unsafe { core::ptr::read_volatile(format.0.get()) };
    // SAFETY: the format is "%s" and its one argument is a NUL-terminated buffer that lives
    // across the call, which copies the string into the trace buffer.
    unsafe { bindings::__trace_bprintk(ip as _, format, text.buf.as_ptr().cast::<c_char>()) };
}

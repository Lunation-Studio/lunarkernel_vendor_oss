// SPDX-License-Identifier: GPL-2.0
//! Source-declared trace events, with the disabled static-key branch in Rust.
use crate::ffi::c_char;
use kernel::str::CStr;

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

impl sealed::Sealed for &CStr {}

// SAFETY: CStr retains a readable NUL-terminated string during the __string copy.
unsafe impl Argument for &CStr {
    type Raw = *const c_char;

    fn raw(&self) -> Self::Raw {
        self.as_char_ptr()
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

/// Declares scalar, fixed byte-array and dynamic string trace fields.
///
/// The build generates `<system>.gen.h` and `lunar_traces.gen.c` in the staged
/// feature. Explicit C field spellings and TP_printk expressions preserve tracefs
/// ABI. Scalar assignments copy named arguments. Explicit C pointer annotations
/// require unsafe-constructed pointer adapters and bounded C field readers.
/// Call `trace::event::enabled()` before computing expensive arguments.
///
/// ```ignore
/// lunar::trace_events! {
///     system: demo,
///     event count(pid: i32, count: u64) {
///         fields: { pid: "pid_t" = pid; count: "u64" = count; }
///         print: r#""pid=%d count=%llu", __entry->pid, __entry->count"#;
///     }
/// }
/// trace::count::emit(pid, count);
/// ```
#[macro_export]
#[allow_internal_unsafe]
macro_rules! trace_events {
    (system: $system:ident, $(headers: [$($header:literal),* $(,)?],)?
        $(event $name:ident($($arg:ident: $ty:ty $(= $c_ty:literal)?),* $(,)?) {
        fields: { $($fields:tt)* }
        $(print_compat: { $($compat:tt)* })?
        print: $print:literal;
    })+) => {
        #[allow(dead_code, reason = "callers may use all, some, or none of the generated event helpers")]
        mod trace {
            $(pub mod $name {
                #[allow(unused_imports, reason = "event argument types may or may not need names from the caller's scope")]
                use super::super::*;
                ::kernel::macros::paste! {
                    // Kernel bindgen structures may contain empty opaque types;
                    // generated prototypes pass those structures only by pointer.
                    #[allow(improper_ctypes, reason = "the lint depends on the chosen argument types and kernel bindings")]
                    extern "C" {
                        static [<__tracepoint_ $name>]: ::kernel::bindings::tracepoint;
                        fn [<rust_do_trace_ $name>]($($arg: <$ty as $crate::trace::Argument>::Raw),*);
                    }
                    const _: crate::__lunar_trace_types::$name = [<rust_do_trace_ $name>];
                    $($(const _: () = assert!($crate::trace::same_text(
                        <$ty as $crate::trace::PointerArgument>::C_TYPE, $c_ty
                    ), "trace pointer C type or const qualification mismatch");)?) *
                    /// Whether this event's C static key is enabled.
                    #[inline(always)]
                    pub fn enabled() -> bool {
                        #[cfg(CONFIG_TRACEPOINTS)]
                        // SAFETY: generated C defines this real tracepoint in the same
                        // composite module; kernel's macro handles the r73/r75 key layout.
                        unsafe { ::kernel::jump_label::static_branch_unlikely!(
                            [<__tracepoint_ $name>], ::kernel::bindings::tracepoint, key
                        ) }
                        #[cfg(not(CONFIG_TRACEPOINTS))]
                        { false }
                    }
                    /// Copies arguments into the event if tracing is enabled.
                    #[inline(always)]
                    pub fn emit($($arg: $ty),*) {
                        if enabled() $(&& <$ty as $crate::trace::Argument>::valid(&$arg))* {
                            // SAFETY: sealed adapters retain readable input for this
                            // synchronous C invocation; generated ABI assertions match.
                            unsafe { [<rust_do_trace_ $name>]($(
                                <$ty as $crate::trace::Argument>::raw(&$arg)
                            ),*) };
                        }
                    }
                }
            })+
        }
    };
}

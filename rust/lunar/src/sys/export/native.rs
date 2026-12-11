// SPDX-License-Identifier: GPL-2.0
//! Native, source-declared exports. The build supplies independently typed ABI assertions.
use crate::{
    bindings,
    task::Task, //
};
use kernel::types::Opaque;

#[doc(hidden)]
pub(crate) mod sealed_argument {
    pub trait Sealed {}
}

use sealed_argument as sealed;

/// An audited export argument. Implementations preserve its C ABI and callback lifetime.
///
/// # Safety
/// `Raw` must be the exact C type. `from_raw` may only create callback-local borrows;
/// `valid` checks required NULL pointers before any conversion. Callers of exported C
/// functions retain each pointed-to allocation for the call, as required by that C API.
#[doc(hidden)]
pub unsafe trait Argument: sealed::Sealed + Sized {
    /// Exact C boundary type, checked against the prototype by the build.
    type Raw: Copy;
    /// The safe argument, reborrowed for this invocation even if Self names a longer lifetime.
    type Borrowed<'a>;

    /// Checks required pointers before converting the whole argument list.
    fn valid(raw: Self::Raw) -> bool;

    /// Converts one argument; context is the command for command-tagged callback addresses.
    /// # Safety
    /// The C API establishes liveness, alignment and access rights for this invocation.
    unsafe fn from_raw<'a>(raw: Self::Raw, context: u32, scope: &'a ()) -> Self::Borrowed<'a>;

    /// Returns the C representation without changing the borrow's lifetime.
    fn as_raw(&self) -> Self::Raw;
}

macro_rules! scalar {
    ($($ty:ty),*) => { $(
        impl sealed::Sealed for $ty {}
        // SAFETY: these scalars have identical C and Rust representations and no borrows.
        unsafe impl Argument for $ty {
            type Raw = Self;
            type Borrowed<'a> = Self;
            fn valid(_: Self) -> bool { true }
            unsafe fn from_raw<'a>(raw: Self, _: u32, _: &'a ()) -> Self { raw }
            fn as_raw(&self) -> Self { *self }
        }
    )* };
}

scalar!(bool, u8, i8, u16, i16, u32, i32, u64, i64, usize, isize);

impl sealed::Sealed for &Task {}

// SAFETY: Task is an Opaque view; shared borrows do not assert exclusive task-field access.
unsafe impl Argument for &Task {
    type Raw = *mut bindings::task_struct;
    type Borrowed<'a> = &'a Task;

    fn valid(raw: Self::Raw) -> bool {
        !raw.is_null()
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> &'a Task {
        // SAFETY: the C export caller keeps the non-NULL task alive throughout the call.
        unsafe { &*raw.cast() }
    }

    fn as_raw(&self) -> Self::Raw {
        self.as_ptr()
    }
}

// Nullable task APIs, including the platform migration query, preserve NULL through forwarding.
impl sealed::Sealed for Option<&Task> {}

// SAFETY: an optional task uses the same scoped shared borrow, with NULL represented by None.
unsafe impl Argument for Option<&Task> {
    type Raw = *mut bindings::task_struct;
    type Borrowed<'a> = Option<&'a Task>;

    fn valid(_: Self::Raw) -> bool {
        true
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        if raw.is_null() {
            None
        } else {
            // SAFETY: the foreign caller retains the non-NULL task for this scoped invocation.
            Some(unsafe { &*raw.cast::<Task>() })
        }
    }

    fn as_raw(&self) -> Self::Raw {
        self.map_or(core::ptr::null_mut(), Task::as_ptr)
    }
}

/// A shared opaque kernel object, borrowed only for the current C invocation.
/// Methods never expose a Rust reference to the underlying C fields.
#[repr(transparent)]
pub struct Object<T>(Opaque<T>);

impl<T> Object<T> {
    /// Raw address for subsystem FFI; dereferencing it requires an independent proof.
    pub fn as_ptr(&self) -> *mut T {
        self.0.get()
    }

    /// # Safety
    /// Pointer is non-NULL, aligned and live throughout the returned borrow.
    pub unsafe fn from_raw<'a>(raw: *mut T) -> &'a Self {
        // SAFETY: caller establishes liveness, and Opaque is representation-transparent.
        unsafe { &*raw.cast() }
    }
}

impl<T> sealed::Sealed for &Object<T> {}

// SAFETY: the opaque shared view creates no C field references or exclusivity promises.
unsafe impl<T: 'static> Argument for &Object<T> {
    type Raw = *mut T;
    type Borrowed<'a> = &'a Object<T>;

    fn valid(raw: Self::Raw) -> bool {
        !raw.is_null()
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        // SAFETY: required pointers were checked and the export caller retains the object.
        unsafe { Object::from_raw(raw) }
    }

    fn as_raw(&self) -> Self::Raw {
        self.as_ptr()
    }
}

impl<T> sealed::Sealed for Option<&Object<T>> {}

// SAFETY: same opaque borrow as above, with NULL explicitly represented by None.
unsafe impl<T: 'static> Argument for Option<&Object<T>> {
    type Raw = *mut T;
    type Borrowed<'a> = Option<&'a Object<T>>;

    fn valid(_: Self::Raw) -> bool {
        true
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        if raw.is_null() {
            None
        } else {
            // SAFETY: C retains the non-NULL object throughout the callback.
            Some(unsafe { Object::from_raw(raw) })
        }
    }

    fn as_raw(&self) -> Self::Raw {
        self.map_or(core::ptr::null_mut(), Object::as_ptr)
    }
}

/// Write-only scalar storage that may be shared, aliased or uninitialized by a C caller.
/// Private plat provider outputs have no initialization guarantee in upstream r73/r75.
/// Only forwarding and C WRITE_ONCE are exposed; no initialized scalar reference is formed.
#[repr(transparent)]
pub struct Shared<T: crate::module_param::Scalar>(Opaque<T>);

impl<T: crate::module_param::Scalar> Shared<T> {
    /// Stores through WRITE_ONCE; no exclusive borrow of foreign storage is asserted.
    pub fn set(&self, value: T) {
        // SAFETY: C APIs using this argument permit writes during the callback.
        unsafe { T::write(self.0.get(), value) }
    }
}

impl<T: crate::module_param::Scalar> sealed::Sealed for &Shared<T> {}

// SAFETY: Shared is opaque, permits aliasing, and delegates shared access to C.
unsafe impl<T: crate::module_param::Scalar + 'static> Argument for &Shared<T> {
    type Raw = *mut T;
    type Borrowed<'a> = &'a Shared<T>;

    fn valid(raw: Self::Raw) -> bool {
        !raw.is_null()
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        // SAFETY: C retains writable scalar storage, and NULL was rejected.
        unsafe { &*raw.cast() }
    }

    fn as_raw(&self) -> Self::Raw {
        self.0.get()
    }
}

/// Zero result used after a rejected NULL argument. Only C scalar/pointer results qualify.
#[doc(hidden)]
pub trait InvalidResult {
    fn invalid() -> Self;
}

macro_rules! invalid_scalar {
    ($($ty:ty),*) => { $(impl InvalidResult for $ty { fn invalid() -> Self { Self::default() } })* };
}

invalid_scalar!((), bool, u8, i8, u16, i16, u32, i32, u64, i64, usize, isize);

impl<T> InvalidResult for *mut T {
    fn invalid() -> Self {
        core::ptr::null_mut()
    }
}

impl<T> InvalidResult for *const T {
    fn invalid() -> Self {
        core::ptr::null()
    }
}

#[doc(hidden)]
pub fn invalid_result<T: InvalidResult>() -> T {
    T::invalid()
}

/// Const byte copy used by native declaration records (no pointer relocations).
#[doc(hidden)]
pub const fn record_bytes<const N: usize>(text: &str) -> [u8; N] {
    assert!(text.len() == N);
    let mut result = [0; N];
    let mut i = 0;
    while i < N {
        result[i] = text.as_bytes()[i];
        i += 1;
    }
    result
}

/// Internal expansion of audited arguments; user bodies retain their own unsafe lint.
///
/// `@meta [gpl] [namespace] [pin] [c_return] [docs]` accumulates the attributes of a native
/// [`#[lunar::export]`](crate::export); each bracket is empty until its attribute is seen once.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_export_native {
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt [$($docs:tt)*] #[doc = $text:literal] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta $gpl $ns $pin $cr [$($docs)* #[doc = $text]] $($rest)* }
    };
    (@meta [] $ns:tt $pin:tt $cr:tt $docs:tt #[gpl] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta ["GPL"] $ns $pin $cr $docs $($rest)* }
    };
    (@meta [$gpl:literal] $ns:tt $pin:tt $cr:tt $docs:tt #[gpl] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: duplicate #[gpl]");
    };
    (@meta $gpl:tt [] $pin:tt $cr:tt $docs:tt #[namespace = $value:literal] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta $gpl [$value] $pin $cr $docs $($rest)* }
    };
    (@meta $gpl:tt [$ns:literal] $pin:tt $cr:tt $docs:tt #[namespace = $value:literal] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: duplicate #[namespace]");
    };
    (@meta $gpl:tt $ns:tt [] $cr:tt $docs:tt #[crc_pin = $value:literal] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta $gpl $ns [$value] $cr $docs $($rest)* }
    };
    (@meta $gpl:tt $ns:tt [$pin:literal] $cr:tt $docs:tt #[crc_pin = $value:literal] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: duplicate #[crc_pin]");
    };
    (@meta $gpl:tt $ns:tt $pin:tt [] $docs:tt #[c_return = $value:literal] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @meta $gpl $ns $pin [$value] $docs $($rest)* }
    };
    (@meta $gpl:tt $ns:tt $pin:tt [$cr:literal] $docs:tt #[c_return = $value:literal] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: duplicate #[c_return]");
    };
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt #[c_header] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: #[c_header] must be the first token, before documentation and attributes");
    };
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt #[$($attr:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: unsupported attribute; a native export takes documentation, #[gpl], #[namespace = \"..\"], #[crc_pin = \"..\"] and #[c_return = \"..\"]");
    };
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt c: $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: the c: field is gone; the C prototype is derived from the Rust signature, with #[c_type] or #[c_return] where it needs a C name");
    };
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt context: $ctx:ident, $($rest:tt)*) => {
        $crate::__lunar_export_native! { @define $gpl $ns $pin $cr $docs $ctx; [$($rest)*] $($rest)* }
    };
    (@meta $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt $($rest:tt)*) => {
        $crate::__lunar_export_native! { @define $gpl $ns $pin $cr $docs 0; [$($rest)*] $($rest)* }
    };
    (@define $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt $ctx:tt; $all:tt
     $vis:vis fn $name:ident ($($(#[c_type = $ct:literal])? $arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? => $handler:path;) => {
        $crate::__lunar_export_native! { @define $gpl $ns $pin $cr $docs $ctx; $all
            $vis fn $name($($(#[c_type = $ct])? $arg: $ty),*) $(-> $ret)? {
                const _: fn($($ty),*) $(-> $ret)? = $handler;
                $handler($($arg),*)
            }
        }
    };
    (@define [$($gpl:literal)?] [$($ns:literal)?] [$($pin:literal)?] [$($cr:literal)?] [$($docs:tt)*] $ctx:tt; $all:tt
     $vis:vis fn $name:ident ($($(#[c_type = $ct:literal])? $arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        $($docs)*
        $vis fn $name($($arg: $ty),*) $(-> $ret)? $body
        const _: () = {
            #[export_name = concat!("__lunar_rs_", stringify!($name))]
            extern "C" fn bridge($($arg: <$ty as $crate::export::Argument>::Raw),*) $(-> $ret)? {
                if !(true $(&& <$ty as $crate::export::Argument>::valid($arg))*) {
                    $crate::hooks::warn_null($crate::__c_str!(stringify!($name)));
                    return $crate::export::invalid_result();
                }
                let _scope = ();
                // SAFETY: each C prototype and argument adapter are independently type checked.
                // The foreign caller retains every object for this invocation. Shared outputs
                // use opaque WRITE_ONCE views; no exclusive scalar borrows are manufactured.
                // The local scope prevents callback borrows from acquiring a static lifetime.
                unsafe { $name($(<$ty as $crate::export::Argument>::from_raw($arg, $ctx, &_scope)),*) }
            }
            const _: crate::__lunar_export_types::$name = bridge;
            // The record: name, kind, namespace, pin and the signature as written, from which
            // the build derives the C prototype again. Each parameter is \x1e, its #[c_type],
            // \x1f and its Rust type; then \x1d, the #[c_return], \x1f and the return type.
            const TEXT: &str = concat!(
                "LEX2\0", stringify!($name), "\0", $($gpl,)? "\0", $($ns,)? "\0", $($pin,)? "\0",
                $("\x1e", $($ct,)? "\x1f", stringify!($ty),)*
                "\x1d", $($cr,)? "\x1f", $(stringify!($ret),)? "\0"
            );
            #[used]
            #[link_section = ".rodata..lunar_export"]
            static RECORD: [u8; TEXT.len()] = $crate::export::record_bytes(TEXT);
        };
    };
    // No form matched: name the first reason, else let rustc report the syntax.
    (@define $gpl:tt $ns:tt $pin:tt $cr:tt $docs:tt $ctx:tt; [$($all:tt)*] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @reject $($all)* }
    };
    (@reject $vis:vis $qualifier:ident fn $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: native exports require a safe fn without qualifiers; a #[c_header] bridge takes unsafe fn");
    };
    (@reject $vis:vis fn $name:ident as $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: native exports take no `as` name; a #[c_header] bridge takes one");
    };
    (@reject $vis:vis fn $name:ident ($($params:tt)*) $($rest:tt)*) => {
        $crate::__lunar_export_native! { @params $($params)* }
    };
    (@reject $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: a native export is [attributes] [context: CMD,] fn name(args) [-> R] with a body or => handler;");
    };
    (@params #[c_type = $value:literal] $($rest:tt)*) => {
        $crate::__lunar_export_native! { @params $($rest)* }
    };
    (@params #[$($attr:tt)*] $($rest:tt)*) => {
        ::core::compile_error!("#[lunar::export]: unsupported parameter attribute; a parameter takes #[c_type = \"..\"] only");
    };
    (@params $first:tt $($rest:tt)*) => {
        $crate::__lunar_export_native! { @params $($rest)* }
    };
    (@params) => {
        ::core::compile_error!("#[lunar::export]: a native export is [attributes] [context: CMD,] fn name(args) [-> R] with a body or => handler;");
    };
}

/// A typed opaque address borrowed for one foreign invocation. It may be a C sentinel;
/// creating it never creates a Rust reference to the pointed-to private structure.
/// Only subsystem FFI may dereference it after establishing that structure's contract.
#[derive(Clone, Copy)]
pub struct OpaqueRef<'a, T> {
    address: *mut T,
    _borrow: core::marker::PhantomData<&'a ()>,
}

impl<T> OpaqueRef<'_, T> {
    /// The original, type-preserving C address (including NULL or a sentinel).
    pub fn as_ptr(&self) -> *mut T {
        self.address
    }
}

impl<T> sealed::Sealed for OpaqueRef<'_, T> {}

// SAFETY: this adapter only preserves an address and callback lifetime; it never dereferences it.
unsafe impl<T> Argument for OpaqueRef<'_, T> {
    type Raw = *mut T;
    type Borrowed<'a> = OpaqueRef<'a, T>;

    fn valid(_: Self::Raw) -> bool {
        true
    }

    unsafe fn from_raw<'a>(address: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        OpaqueRef {
            address,
            _borrow: core::marker::PhantomData,
        }
    }

    fn as_raw(&self) -> Self::Raw {
        self.address
    }
}

impl Object<bindings::cpumask> {
    /// Samples the first bitmap word using C READ_ONCE, retaining stock arm64 ABI semantics.
    ///
    /// # Safety
    /// The first bitmap word must have been initialized. Export output pointers may refer
    /// to uninitialized storage; their opaque borrow alone only permits writes/forwarding.
    pub unsafe fn first_word(&self) -> usize {
        // SAFETY: the view retains the allocation and the caller establishes initialization.
        unsafe { <usize as crate::module_param::Scalar>::read(self.as_ptr().cast()) }
    }

    /// Updates the first bitmap word through C WRITE_ONCE, permitting foreign shared aliases.
    pub fn set_first_word(&self, value: usize) {
        // SAFETY: the exported C cpumask argument permits writes, without Rust exclusivity.
        unsafe { <usize as crate::module_param::Scalar>::write(self.as_ptr().cast(), value) }
    }
}

/// First-word mask of all possible CPU ids, matching the stock 64-bit expression.
pub fn all_cpu_word() -> usize {
    // SAFETY: nr_cpu_ids is initialized by the kernel and remains stable during module use.
    let count = unsafe { bindings::nr_cpu_ids };
    usize::MAX >> ((0u32.wrapping_sub(count)) & 63)
}

/// A const-qualified foreign address, borrowed only for one export invocation.
/// Dereferencing still requires the subsystem's initialization/liveness proof.
#[derive(Clone, Copy)]
pub struct ConstRef<'a, T> {
    address: *const T,
    _borrow: core::marker::PhantomData<&'a ()>,
}

impl<T> ConstRef<'_, T> {
    /// Returns the address without dereferencing it.
    pub fn as_ptr(&self) -> *const T {
        self.address
    }
}

impl<T> sealed::Sealed for ConstRef<'_, T> {}

// SAFETY: preserves const pointee identity and ties the address to the export scope;
// no reference to foreign fields or permission to write is manufactured.
unsafe impl<T> Argument for ConstRef<'_, T> {
    type Raw = *const T;
    type Borrowed<'a> = ConstRef<'a, T>;

    fn valid(_: Self::Raw) -> bool {
        true
    }

    unsafe fn from_raw<'a>(address: Self::Raw, _: u32, _: &'a ()) -> Self::Borrowed<'a> {
        ConstRef {
            address,
            _borrow: core::marker::PhantomData,
        }
    }

    fn as_raw(&self) -> Self::Raw {
        self.address
    }
}

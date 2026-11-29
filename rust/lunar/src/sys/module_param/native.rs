// SPDX-License-Identifier: GPL-2.0

//! Native declarations use the kernel's own parameter operations and module-local storage.

use crate::bindings;
use crate::ffi::c_char;
use core::{
    marker::PhantomData,
    ptr, //
};
use kernel::str::CStr;

/// Immutable C parameter descriptor, including its ABI alignment and union.
#[doc(hidden)]
#[repr(transparent)]
pub struct Descriptor(pub bindings::kernel_param);

// SAFETY: descriptors are immutable. Their arg pointers refer to module-local C-compatible
// storage accessed only through the kernel parameter operations and READ_ONCE/WRITE_ONCE.
unsafe impl Sync for Descriptor {}

/// Immutable callback operations with the bindgen C ABI.
#[doc(hidden)]
#[repr(transparent)]
pub struct Operations(pub bindings::kernel_param_ops);

// SAFETY: the table is immutable and contains only function pointers and scalar flags.
unsafe impl Sync for Operations {}

/// Makes the exact C MODULE_PARAM_PREFIX or __MODULE_INFO_PREFIX byte string.
#[doc(hidden)]
pub const fn name_len(module: &[u8], suffix: &str, builtin: bool) -> usize {
    suffix.len() + 1 + if builtin { module.len() } else { 0 }
}

/// Concatenates a module prefix, suffix, and terminating NUL in static storage.
#[doc(hidden)]
pub const fn name_bytes<const N: usize>(module: &[u8], suffix: &str, builtin: bool) -> [u8; N] {
    let mut out = [0; N];
    let mut at = 0;
    if builtin {
        assert!(module.len() <= 56); // C MAX_PARAM_PREFIX_LEN, including the dot.
        while at + 1 < module.len() {
            out[at] = module[at];
            at += 1;
        }
        out[at] = b'.';
        at += 1;
    }
    let bytes = suffix.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        assert!(bytes[index] != 0);
        out[at] = bytes[index];
        at += 1;
        index += 1;
    }
    assert!(at + 1 == N);
    out
}

/// Checks the same permission inequalities as C VERIFY_OCTAL_PERMISSIONS.
#[doc(hidden)]
pub const fn permissions(perm: u16) -> u16 {
    assert!(perm <= 0o777);
    assert!(((perm >> 6) & 4) >= ((perm >> 3) & 4));
    assert!(((perm >> 3) & 4) >= (perm & 4));
    assert!(((perm >> 6) & 2) >= ((perm >> 3) & 2));
    assert!(perm & 2 == 0);
    perm
}

/// An opaque READ_ONCE pointer snapshot; it never permits dereferencing a replaced string.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CharpSnapshot(*const c_char);

impl CharpSnapshot {
    /// Whether the C parameter currently contains NULL.
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

/// A native charp parameter. Contents can only be borrowed while holding its parameter lock.
pub struct NativeCharp {
    storage: fn() -> *const *mut c_char,
    module: fn() -> *mut bindings::module,
}

impl NativeCharp {
    /// Creates a view of permanent module-local charp storage.
    ///
    /// # Safety
    ///
    /// The storage is live while this view can be used, is initialized to NULL or a terminated
    /// string, and is changed/freed only by param_ops_charp under this module's parameter lock.
    /// `module()` is the defining module's THIS_MODULE (NULL for a builtin).
    #[doc(hidden)]
    pub const unsafe fn new(
        storage: fn() -> *const *mut c_char,
        module: fn() -> *mut bindings::module,
    ) -> Self {
        Self { storage, module }
    }

    /// Samples the pointer, without borrowing its possibly concurrently freed contents.
    pub fn get(&self) -> CharpSnapshot {
        // SAFETY: the declaration retains the pointer storage; C supplies READ_ONCE semantics.
        CharpSnapshot(unsafe { bindings::shim_read_charp((self.storage)()) })
    }

    /// Locks this module's parameters. Process context only; may sleep.
    ///
    /// Do not call from parameter callbacks, which already hold this non-recursive lock.
    pub fn lock(&self) -> CharpGuard<'_> {
        let module = (self.module)();
        // SAFETY: the declaration supplies the live defining module, or NULL for builtins.
        unsafe { bindings::kernel_param_lock(module) };
        CharpGuard {
            value: self,
            module,
            _not_send: PhantomData,
        }
    }
}

/// Holds the parameter lock against charp replacement, freeing and reads on other CPUs.
#[must_use]
pub struct CharpGuard<'a> {
    value: &'a NativeCharp,
    module: *mut bindings::module,
    _not_send: PhantomData<*mut ()>,
}

impl CharpGuard<'_> {
    /// Borrows the string until this guard is released; NULL becomes None.
    pub fn get(&self) -> Option<&CStr> {
        // SAFETY: the pointer storage is live and the held lock excludes replacement/freeing.
        let value = unsafe { ptr::read((self.value.storage)()) };
        if value.is_null() {
            None
        } else {
            // SAFETY: the declaration and param_ops_charp maintain a terminated string;
            // its borrow cannot outlive the lock guard.
            Some(unsafe { CStr::from_char_ptr(value) })
        }
    }
}

impl Drop for CharpGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard holds the corresponding lock on this task, exactly once.
        unsafe { bindings::kernel_param_unlock(self.module) };
    }
}

/// Emits the exact module-local C descriptor and optional description.
///
/// # Safety
///
/// The supplied operations and arg must match, retain initialized storage for the module's
/// lifetime, and preserve the parameter lock protocol. Use the safe declaration frontends.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_descriptor {
    (unsafe; $name:ident, $ops:expr, $arg:expr $(, $desc:literal)?) => {
        $crate::__lunar_param_descriptor!(unsafe; emit; $name, $ops, $arg $(, $desc)?);
    };
    (unsafe; $info:ident; $name:ident, $ops:expr, $arg:expr $(, $desc:literal)?) => {
        static PARAM_NAME: [u8; $crate::module_param::name_len(crate::__LOG_PREFIX, stringify!($name), !cfg!(MODULE))] =
            $crate::module_param::name_bytes(crate::__LOG_PREFIX, stringify!($name), !cfg!(MODULE));
        #[used]
        #[link_section = "__param"]
        static DESCRIPTOR: $crate::module_param::Descriptor = $crate::module_param::Descriptor($crate::bindings::kernel_param {
            name: PARAM_NAME.as_ptr().cast(),
            mod_: crate::THIS_MODULE.as_ptr(),
            ops: $ops,
            perm: $crate::module_param::permissions(PERM),
            level: -1,
            flags: 0,
            __bindgen_anon_1: $crate::bindings::kernel_param__bindgen_ty_1 { arg: $arg },
        });
        $crate::__lunar_param_description!($info; $name $(, $desc)?);
    };
}

/// Emits an individual description, or defers it to an ordered declaration group.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_description {
    (emit; $name:ident, $desc:literal) => {
        #[used(compiler)]
        #[link_section = ".modinfo"]
        static DESCRIPTION: [u8; $crate::module_param::name_len(
            crate::__LOG_PREFIX,
            concat!("parm=", stringify!($name), ":", $desc),
            !cfg!(MODULE),
        )] = $crate::module_param::name_bytes(
            crate::__LOG_PREFIX,
            concat!("parm=", stringify!($name), ":", $desc),
            !cfg!(MODULE),
        );
    };
    (emit; $name:ident) => {};
    (silent; $name:ident $(, $desc:literal)?) => {};
}

/// Declares a native scalar or charp parameter without a C bridge.
///
/// ```ignore
/// lunar::declare_param! { static LIMIT: uint = 12, name: limit, perm: 0o644, description: "Limit"; }
/// lunar::declare_param! { static TEXT: charp = "hello", name: text, perm: 0o644; }
/// // Scalar spellings: bool, int, uint, long, ulong. Access with LIMIT.get()/set().
/// // Access charp contents with TEXT.lock().get(); TEXT.get() is only an opaque snapshot.
/// ```
#[macro_export]
#[allow_internal_unsafe]
macro_rules! declare_param {
    ($(#[$meta:meta])* $vis:vis static $id:ident: bool = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_scalar!(unsafe; [$($meta),*] $vis $id: bool = $default; $name, $perm, param_ops_bool, "bool" $(, $desc)?);
    };
    ($(#[$meta:meta])* $vis:vis static $id:ident: int = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_scalar!(unsafe; [$($meta),*] $vis $id: i32 = $default; $name, $perm, param_ops_int, "int" $(, $desc)?);
    };
    ($(#[$meta:meta])* $vis:vis static $id:ident: uint = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_scalar!(unsafe; [$($meta),*] $vis $id: u32 = $default; $name, $perm, param_ops_uint, "uint" $(, $desc)?);
    };
    ($(#[$meta:meta])* $vis:vis static $id:ident: long = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_scalar!(unsafe; [$($meta),*] $vis $id: isize = $default; $name, $perm, param_ops_long, "long" $(, $desc)?);
    };
    ($(#[$meta:meta])* $vis:vis static $id:ident: ulong = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_scalar!(unsafe; [$($meta),*] $vis $id: usize = $default; $name, $perm, param_ops_ulong, "ulong" $(, $desc)?);
    };
    ($(#[$meta:meta])* $vis:vis static $id:ident: charp = $default:literal, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_charp!(unsafe; emit; [$($meta),*] $vis $id = $default; $name, $perm $(, $desc)?);
    };
}

/// Instantiates charp storage while selecting individual or grouped metadata.
///
/// # Safety
///
/// A silent declaration must be accompanied by its group's exact C metadata.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_charp {
    (unsafe; $info:ident; [$($meta:meta),*] $vis:vis $id:ident = $default:literal; $name:ident, $perm:expr $(, $desc:literal)?) => {
        $(#[$meta])*
        $vis static $id: $crate::module_param::NativeCharp = {
            static mut STORAGE: *mut $crate::ffi::c_char = ::kernel::c_str!($default).as_char_ptr().cast_mut();
            const PERM: u16 = $perm;
            $crate::__lunar_param_type!($info; $name, "charp");
            $crate::__lunar_param_descriptor!(unsafe; $info; $name, ::core::ptr::addr_of!($crate::bindings::param_ops_charp), ::core::ptr::addr_of!(STORAGE).cast_mut().cast() $(, $desc)?);
            // SAFETY: only kernel charp operations replace/free this module-local pointer;
            // the initial string is permanent and the lock belongs to the defining module.
            unsafe { $crate::module_param::NativeCharp::new(|| ::core::ptr::addr_of!(STORAGE), || crate::THIS_MODULE.as_ptr()) }
        };
    };
}

/// Instantiates scalar storage in the caller, never in lunar.o.
///
/// # Safety
///
/// The C ops, type name and Rust storage type must identify the same scalar ABI.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_scalar {
    (unsafe; [$($meta:meta),*] $vis:vis $id:ident: $ty:ty = $default:expr; $name:ident, $perm:expr, $ops:ident, $kind:literal $(, $desc:literal)?) => {
        $crate::__lunar_param_scalar!(unsafe; @mode emit; [$($meta),*] $vis $id: $ty = $default; $name, $perm, $ops, $kind $(, $desc)?);
    };
    (unsafe; @mode $info:ident; [$($meta:meta),*] $vis:vis $id:ident: $ty:ty = $default:expr; $name:ident, $perm:expr, $ops:ident, $kind:literal $(, $desc:literal)?) => {
        $(#[$meta])*
        $vis static $id: $crate::module_param::Param<$ty> = {
            static mut STORAGE: $ty = $default;
            const PERM: u16 = $perm;
            $crate::__lunar_param_type!($info; $name, $kind);
            $crate::__lunar_param_descriptor!(unsafe; $info; $name, ::core::ptr::addr_of!($crate::bindings::$ops), ::core::ptr::addr_of!(STORAGE).cast_mut().cast() $(, $desc)?);
            // SAFETY: this declaration owns aligned initialized C-compatible storage, and
            // only C parameter operations and READ_ONCE/WRITE_ONCE access its contents.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
}

/// Emits scalar parmtype modinfo before the optional parm description, like module_param_named.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_type {
    ($name:ident, $kind:literal) => {
        $crate::__lunar_param_type!(emit; $name, $kind);
    };
    (emit; $name:ident, $kind:literal) => {
        #[used(compiler)]
        #[link_section = ".modinfo"]
        static TYPE: [u8; $crate::module_param::name_len(
            crate::__LOG_PREFIX,
            concat!("parmtype=", stringify!($name), ":", $kind),
            !cfg!(MODULE),
        )] = $crate::module_param::name_bytes(
            crate::__LOG_PREFIX,
            concat!("parmtype=", stringify!($name), ":", $kind),
            !cfg!(MODULE),
        );
    };
    (silent; $name:ident, $kind:literal) => {};
}

/// Declares a native callback parameter using ParamCb and the exact kernel_param_ops ABI.
///
/// A value is required (NOARG is clear), matching legacy LUNAR_RUST_PARAM_CB.
/// Callbacks run under the parameter lock and must not acquire it recursively.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! declare_param_cb {
    ($id:ident: $handler:ty, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        $crate::__lunar_param_callback!(unsafe; emit; $id: $handler, name: $name, perm: $perm $(, description: $desc)?;);
    };
}

/// Instantiates the callback ABI while selecting individual or grouped metadata.
///
/// # Safety
///
/// A silent declaration must be accompanied by its group's exact C metadata.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_callback {
    (unsafe; $info:ident; $id:ident: $handler:ty, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?;) => {
        const _: () = {
            #[export_name = concat!("lunar_param.set.", module_path!(), "::", stringify!($id))]
            unsafe extern "C" fn set(value: *const $crate::ffi::c_char, _: *const $crate::bindings::kernel_param) -> $crate::ffi::c_int {
                if value.is_null() { return ::kernel::error::code::EINVAL.to_errno(); }
                // SAFETY: the kernel supplies a terminated value for this synchronous call.
                let value = unsafe { ::kernel::str::CStr::from_char_ptr(value) };
                <$handler as $crate::module_param::ParamCb>::set(value).map_or_else(|e| e.to_errno(), |()| 0)
            }
            #[export_name = concat!("lunar_param.get.", module_path!(), "::", stringify!($id))]
            unsafe extern "C" fn get(buf: *mut $crate::ffi::c_char, _: *const $crate::bindings::kernel_param) -> $crate::ffi::c_int {
                if buf.is_null() { return ::kernel::error::code::EINVAL.to_errno(); }
                // SAFETY: the kernel gives this callback exclusive access to a sysfs page.
                let mut buf = unsafe { $crate::sysfs::SysfsBuf::from_raw(buf) };
                match <$handler as $crate::module_param::ParamCb>::get(&mut buf) {
                    Ok(n) if n <= buf.len() => n as $crate::ffi::c_int,
                    Ok(_) => ::kernel::error::code::EINVAL.to_errno(),
                    Err(e) => e.to_errno(),
                }
            }
            #[used]
            #[link_section = ".rodata..lunar_kcfi"]
            static KCFI_SET: $crate::hooks::NamedKcfiRecord<unsafe extern "C" fn(*const $crate::ffi::c_char, *const $crate::bindings::kernel_param) -> $crate::ffi::c_int> =
                $crate::hooks::NamedKcfiRecord { function: set, caller: &b"param_attr_store\0"[0], name: &concat!("lunar_param.set.", module_path!(), "::", stringify!($id), "\0").as_bytes()[0] };
            #[used]
            #[link_section = ".rodata..lunar_kcfi"]
            static KCFI_GET: $crate::hooks::NamedKcfiRecord<unsafe extern "C" fn(*mut $crate::ffi::c_char, *const $crate::bindings::kernel_param) -> $crate::ffi::c_int> =
                $crate::hooks::NamedKcfiRecord { function: get, caller: &b"param_attr_show\0"[0], name: &concat!("lunar_param.get.", module_path!(), "::", stringify!($id), "\0").as_bytes()[0] };
            static OPS: $crate::module_param::Operations = $crate::module_param::Operations($crate::bindings::kernel_param_ops {
                flags: 0, set: Some(set), get: Some(get), free: None,
            });
            const PERM: u16 = $perm;
            $crate::__lunar_param_descriptor!(unsafe; $info; $name, &OPS.0, ::core::ptr::null_mut() $(, $desc)?);
        };
    };
}

/// Computes the size of a group's ordered, NUL-separated modinfo records.
#[doc(hidden)]
pub const fn info_len(module: &[u8], records: &[&str], builtin: bool) -> usize {
    let mut len = 0;
    let mut index = 0;
    while index < records.len() {
        len += name_len(module, records[index], builtin);
        index += 1;
    }
    len
}

/// Emits a single metadata array so LLVM cannot reorder individual parameter records.
#[doc(hidden)]
pub const fn info_bytes<const N: usize>(module: &[u8], records: &[&str], builtin: bool) -> [u8; N] {
    let mut out = [0; N];
    let mut at = 0;
    let mut index = 0;
    while index < records.len() {
        if builtin {
            assert!(module.len() <= 56);
            let mut byte = 0;
            while byte + 1 < module.len() {
                out[at] = module[byte];
                at += 1;
                byte += 1;
            }
            out[at] = b'.';
            at += 1;
        }
        let bytes = records[index].as_bytes();
        let mut byte = 0;
        while byte < bytes.len() {
            assert!(bytes[byte] != 0);
            out[at] = bytes[byte];
            at += 1;
            byte += 1;
        }
        at += 1;
        index += 1;
    }
    assert!(at == N);
    out
}

/// Declares parameters together, preserving C declaration order in modinfo on both compilers.
///
/// Each `param { ... }` uses the `declare_param!` syntax; each `callback { ... }`
/// uses `declare_param_cb!`. Use one group for all parameters when comparing full
/// modinfo output with C: LLVM 22 reorders separate Rust metadata statics.
///
/// ```ignore
/// lunar::declare_params! {
///     param { static LIMIT: uint = 12, name: limit, perm: 0o644; }
///     param { static TEXT: charp = "hello", name: text, perm: 0o644; }
///     callback { limit_cb: Handler, name: limit_cb, perm: 0o640; }
/// }
/// ```
#[macro_export]
#[allow_internal_unsafe]
macro_rules! declare_params {
    ($($items:tt)*) => { $crate::__lunar_param_group!(unsafe; @parse [] [] $($items)*); };
}

/// Collects declarations and their metadata in the same lexical order.
///
/// # Safety
///
/// Only the safe group frontend may suppress metadata on individual declarations.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_param_group {
    (unsafe; @parse [$($items:tt)*] [$($records:expr,)*]) => {
        $($items)*
        const _: () = {
            #[used(compiler)]
            #[link_section = ".modinfo"]
            static INFO: [u8; $crate::module_param::info_len(crate::__LOG_PREFIX, &[$($records,)*], !cfg!(MODULE))] =
                $crate::module_param::info_bytes(crate::__LOG_PREFIX, &[$($records,)*], !cfg!(MODULE));
        };
    };
    (unsafe; @parse [$($items:tt)*] [$($records:expr,)*]
     param { $(#[$meta:meta])* $vis:vis static $id:ident: charp = $default:literal, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?; }
     $($rest:tt)*) => {
        $crate::__lunar_param_group!(unsafe; @parse [
            $($items)*
            $crate::__lunar_param_charp!(unsafe; silent; [$($meta),*] $vis $id = $default; $name, $perm $(, $desc)?);
        ] [
            $($records,)* concat!("parmtype=", stringify!($name), ":charp"),
            $(concat!("parm=", stringify!($name), ":", $desc),)?
        ] $($rest)*);
    };
    (unsafe; @parse [$($items:tt)*] [$($records:expr,)*]
     param { $(#[$meta:meta])* $vis:vis static $id:ident: $kind:ident = $default:expr, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?; }
     $($rest:tt)*) => {
        $crate::__lunar_param_group!(unsafe; @parse [
            $($items)*
            $crate::__lunar_group_scalar!(unsafe; $kind; [$($meta),*] $vis $id = $default; $name, $perm);
        ] [
            $($records,)* concat!("parmtype=", stringify!($name), ":", stringify!($kind)),
            $(concat!("parm=", stringify!($name), ":", $desc),)?
        ] $($rest)*);
    };
    (unsafe; @parse [$($items:tt)*] [$($records:expr,)*]
     callback { $id:ident: $handler:ty, name: $name:ident, perm: $perm:expr $(, description: $desc:literal)?; }
     $($rest:tt)*) => {
        $crate::__lunar_param_group!(unsafe; @parse [
            $($items)*
            $crate::__lunar_param_callback!(unsafe; silent; $id: $handler, name: $name, perm: $perm;);
        ] [$($records,)* $(concat!("parm=", stringify!($name), ":", $desc),)?] $($rest)*);
    };
}

/// Maps the audited scalar spellings to their exact C storage and operations.
///
/// # Safety
///
/// Only the declaration group may invoke this metadata-suppressing backend.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_group_scalar {
    (unsafe; bool; [$($meta:meta),*] $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr) => {
        $crate::__lunar_param_scalar!(unsafe; @mode silent; [$($meta),*] $vis $id: bool = $default; $name, $perm, param_ops_bool, "bool");
    };
    (unsafe; int; [$($meta:meta),*] $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr) => {
        $crate::__lunar_param_scalar!(unsafe; @mode silent; [$($meta),*] $vis $id: i32 = $default; $name, $perm, param_ops_int, "int");
    };
    (unsafe; uint; [$($meta:meta),*] $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr) => {
        $crate::__lunar_param_scalar!(unsafe; @mode silent; [$($meta),*] $vis $id: u32 = $default; $name, $perm, param_ops_uint, "uint");
    };
    (unsafe; long; [$($meta:meta),*] $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr) => {
        $crate::__lunar_param_scalar!(unsafe; @mode silent; [$($meta),*] $vis $id: isize = $default; $name, $perm, param_ops_long, "long");
    };
    (unsafe; ulong; [$($meta:meta),*] $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr) => {
        $crate::__lunar_param_scalar!(unsafe; @mode silent; [$($meta),*] $vis $id: usize = $default; $name, $perm, param_ops_ulong, "ulong");
    };
}

/// Native scalar parameters whose owned storage keeps a pre-existing C linker name.
/// Existing C EXPORT_SYMBOL declarations can continue to export that storage with their exact
/// C scalar types/CRCs; the macro defines no ksymtab. Parameter operations and safe get/set access
/// are identical to declare_param!, with ordered modinfo for the entire declaration group.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! named_scalar_params {
    ($($vis:vis static $id:ident: $kind:ident = $default:expr, name: $name:ident,
       perm: $perm:expr, symbol: $symbol:literal;)+) => {
        $($crate::__lunar_named_scalar!($kind; $vis $id = $default; $name, $perm, $symbol);)+
        const _: () = {
            #[used(compiler)]
            #[link_section = ".modinfo"]
            static INFO: [u8; $crate::module_param::info_len(crate::__LOG_PREFIX,
                &[$(concat!("parmtype=", stringify!($name), ":", stringify!($kind))),+], !cfg!(MODULE))] =
                $crate::module_param::info_bytes(crate::__LOG_PREFIX,
                    &[$(concat!("parmtype=", stringify!($name), ":", stringify!($kind))),+], !cfg!(MODULE));
        };
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_named_scalar {
    (uint; $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr, $symbol:literal) => {
        $crate::__lunar_named_scalar!(@emit $vis $id: u32 = $default; $name, $perm, $symbol, param_ops_uint);
    };
    (int; $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr, $symbol:literal) => {
        $crate::__lunar_named_scalar!(@emit $vis $id: i32 = $default; $name, $perm, $symbol, param_ops_int);
    };
    (ulong; $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr, $symbol:literal) => {
        $crate::__lunar_named_scalar!(@emit $vis $id: usize = $default; $name, $perm, $symbol, param_ops_ulong);
    };
    (bool; $vis:vis $id:ident = $default:expr; $name:ident, $perm:expr, $symbol:literal) => {
        $crate::__lunar_named_scalar!(@emit $vis $id: bool = $default; $name, $perm, $symbol, param_ops_bool);
    };
    (@emit $vis:vis $id:ident: $ty:ty = $default:expr; $name:ident, $perm:expr, $symbol:literal, $ops:ident) => {
        $vis static $id: $crate::module_param::Param<$ty> = {
            #[export_name = $symbol]
            static mut STORAGE: $ty = $default;
            const PERM: u16 = $perm;
            $crate::__lunar_param_descriptor!(unsafe; silent; $name,
                ::core::ptr::addr_of!($crate::bindings::$ops), ::core::ptr::addr_of!(STORAGE).cast_mut().cast());
            // SAFETY: this declaration owns permanently addressed C scalar storage. C readers
            // use the same declared scalar type and READ_ONCE; kernel parameter ops serialize writes.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
}

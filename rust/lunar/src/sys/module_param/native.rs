// SPDX-License-Identifier: GPL-2.0

//! Native declarations use the kernel's own parameter operations and module-local storage.

use crate::bindings;
use crate::ffi::c_char;
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    ptr, //
};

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
    crate::Perm::octal(perm).verified().mode()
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
            Some(unsafe { CStr::from_ptr(value.cast()) })
        }
    }
}

impl Drop for CharpGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard holds the corresponding lock on this task, exactly once.
        unsafe { bindings::kernel_param_unlock(self.module) };
    }
}

/// Computes the size of a block's ordered, NUL-separated modinfo records; disabled records
/// (an entry under a false `#[cfg]`) take no space.
#[doc(hidden)]
pub const fn records_len(module: &[u8], records: &[(bool, &str)], builtin: bool) -> usize {
    let mut len = 0;
    let mut index = 0;
    while index < records.len() {
        if records[index].0 {
            len += name_len(module, records[index].1, builtin);
        }
        index += 1;
    }
    len
}

/// Emits a block's records as one array, so LLVM cannot reorder the parameters' records.
#[doc(hidden)]
pub const fn records_bytes<const N: usize>(
    module: &[u8],
    records: &[(bool, &str)],
    builtin: bool,
) -> [u8; N] {
    let mut out = [0; N];
    let mut at = 0;
    let mut index = 0;
    while index < records.len() {
        if !records[index].0 {
            index += 1;
            continue;
        }
        if builtin {
            assert!(module.len() <= 56); // C MAX_PARAM_PREFIX_LEN, including the dot.
            let mut byte = 0;
            while byte + 1 < module.len() {
                out[at] = module[byte];
                at += 1;
                byte += 1;
            }
            out[at] = b'.';
            at += 1;
        }
        let bytes = records[index].1.as_bytes();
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

/// The backend of `lunar::params!`, which normalises its input.
///
/// # Safety
///
/// Only the `params!` frontend may invoke this: the records must be exactly those of the items.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __params {
    (records: [$($record:expr,)*], items: [$($kind:ident { $($field:tt)* },)*],) => {
        $($crate::__params!(@$kind { $($field)* });)*
        const _: () = {
            const RECORDS: &[(bool, &str)] = &[$($record,)*];
            #[used(compiler)]
            #[link_section = ".modinfo"]
            static INFO: [u8; $crate::module_param::records_len(crate::__LOG_PREFIX, RECORDS, !cfg!(MODULE))] =
                $crate::module_param::records_bytes(crate::__LOG_PREFIX, RECORDS, !cfg!(MODULE));
        };
    };
    (@scalar {
        attrs: [$($attr:tt)*], vis: [$($vis:tt)*], id: $id:ident, name: $name:ident, perm: $perm:expr,
        ty: ($ty:ty), ops: $ops:ident, kind: $kind:literal, default: ($default:expr),
        symbol: [$($symbol:literal)?], prefix: [$($prefix:ident)?],
    }) => {
        $($attr)*
        $($vis)* static $id: $crate::module_param::Param<$ty> = {
            $(#[export_name = $symbol])?
            static mut STORAGE: $ty = $default;
            const PERM: u16 = $perm;
            $crate::__params!(@descriptor $name, [$($prefix)?],
                ::core::ptr::addr_of!($crate::bindings::$ops),
                ::core::ptr::addr_of!(STORAGE).cast_mut().cast());
            // SAFETY: this declaration owns aligned initialized C-compatible storage, and
            // only C parameter operations and READ_ONCE/WRITE_ONCE access its contents.
            unsafe { $crate::module_param::Param::new(|| ::core::ptr::addr_of_mut!(STORAGE)) }
        };
    };
    (@charp {
        attrs: [$($attr:tt)*], vis: [$($vis:tt)*], id: $id:ident, name: $name:ident, perm: $perm:expr,
        ty: ($ty:ty), default: ($default:expr),
    }) => {
        $($attr)*
        $($vis)* static $id: $crate::module_param::NativeCharp = {
            // The written type must be `&CStr` (the core C string).
            const _: ::core::option::Option<$ty> = ::core::option::Option::<&'static ::core::ffi::CStr>::None;
            const DEFAULT: &::core::ffi::CStr = $default;
            static mut STORAGE: *mut $crate::ffi::c_char = DEFAULT.as_ptr().cast_mut().cast();
            const PERM: u16 = $perm;
            $crate::__params!(@descriptor $name, [],
                ::core::ptr::addr_of!($crate::bindings::param_ops_charp),
                ::core::ptr::addr_of!(STORAGE).cast_mut().cast());
            // SAFETY: only kernel charp operations replace/free this module-local pointer;
            // the initial string is permanent and the lock belongs to the defining module.
            unsafe { $crate::module_param::NativeCharp::new(|| ::core::ptr::addr_of!(STORAGE), || crate::THIS_MODULE.as_ptr()) }
        };
    };
    (@array {
        attrs: [$($attr:tt)*], vis: [$($vis:tt)*], id: $id:ident, name: $name:ident, perm: $perm:expr,
        ty: ($ty:ty), len: ($len:expr), ops: $ops:ident, default: ($default:expr),
    }) => {
        $($attr)*
        $($vis)* static $id: $crate::module_param::ParamArray<$ty, $len> = {
            static mut STORAGE: [$ty; $len] = $default;
            static ARRAY: $crate::module_param::ArrayDescriptor =
                $crate::module_param::ArrayDescriptor($crate::bindings::kparam_array {
                    max: $len,
                    elemsize: ::core::mem::size_of::<$ty>() as u32,
                    num: ::core::ptr::null_mut(),
                    ops: ::core::ptr::addr_of!($crate::bindings::$ops),
                    elem: ::core::ptr::addr_of!(STORAGE).cast_mut().cast(),
                });
            const PERM: u16 = $perm;
            $crate::__params!(@descriptor $name, [],
                ::core::ptr::addr_of!($crate::bindings::param_array_ops),
                ::core::ptr::addr_of!(ARRAY.0).cast_mut().cast());
            // SAFETY: this declaration owns the aligned, initialized C-compatible elements, and
            // only the kernel array operations and READ_ONCE/WRITE_ONCE access them.
            unsafe { $crate::module_param::ParamArray::new(|| ::core::ptr::addr_of_mut!(STORAGE).cast()) }
        };
    };
    (@callback {
        attrs: [$($attr:tt)*], vis: [], id: $id:ident, name: $name:ident, perm: $perm:expr,
        handler: ($handler:ty),
    }) => {
        $($attr)*
        const _: () = {
            #[export_name = concat!("lunar_param.set.", module_path!(), "::", stringify!($id))]
            unsafe extern "C" fn set(value: *const $crate::ffi::c_char, _: *const $crate::bindings::kernel_param) -> $crate::ffi::c_int {
                if value.is_null() { return ::kernel::error::code::EINVAL.to_errno(); }
                // SAFETY: the kernel supplies a terminated value for this synchronous call.
                let value = unsafe { ::core::ffi::CStr::from_ptr(value.cast()) };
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
            $crate::__params!(@descriptor $name, [], &OPS.0, ::core::ptr::null_mut());
        };
    };
    // The C descriptor in `__param`, named `<module>.<name>` built in (`<prefix>.<name>` with a
    // prefix) and `<name>` in a loadable module, as C MODULE_PARAM_PREFIX does.
    (@descriptor $name:ident, [$($prefix:ident)?], $ops:expr, $arg:expr) => {
        const PREFIX: &[u8] = $crate::__params!(@prefix [$($prefix)?]);
        static PARAM_NAME: [u8; $crate::module_param::name_len(PREFIX, stringify!($name), !cfg!(MODULE))] =
            $crate::module_param::name_bytes(PREFIX, stringify!($name), !cfg!(MODULE));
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
    };
    (@prefix []) => { crate::__LOG_PREFIX };
    (@prefix [$prefix:ident]) => { concat!(stringify!($prefix), "\0").as_bytes() };
}

/// Immutable C array-parameter descriptor (`struct kparam_array`), for `params!` arrays.
#[doc(hidden)]
#[repr(transparent)]
pub struct ArrayDescriptor(pub bindings::kparam_array);

// SAFETY: the descriptor is immutable. Its pointers refer to the element operations and to
// module-local storage that only the kernel parameter operations and READ_ONCE/WRITE_ONCE touch.
unsafe impl Sync for ArrayDescriptor {}

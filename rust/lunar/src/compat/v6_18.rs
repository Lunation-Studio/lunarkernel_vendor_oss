// SPDX-License-Identifier: GPL-2.0
//
// Lunar's own: the few 6.18-specific adapters that let one source of the shared modules
// (debugfs, firmware) build against both the r73 and the r75 `kernel` crate.

use crate::ffi::c_void;

pub(crate) use core::ffi::CStr as DriverName;

pub(crate) fn driver_name(name: &core::ffi::CStr) -> &DriverName {
    name
}

use crate::{
    bindings,
    device::Device, //
};
use kernel::{
    bindings as raw,
    types::Opaque,
    uaccess::UserPtr, //
};

#[inline]
pub(crate) unsafe fn register_sysctl(
    path: *const crate::ffi::c_char,
    entries: *const bindings::ctl_table,
    len: usize,
) -> *mut bindings::ctl_table_header {
    // SAFETY: The caller supplies the path and a live table of len entries.
    unsafe { bindings::register_sysctl_sz(path, entries, len) }
}

/// C `cpumask_copy()` through raw pointers: `dst` has one writer, but C code may read it on another
/// CPU meanwhile and see old and new bits mixed, as in C, which a `&mut Cpumask` would deny. Both
/// are full C masks for the call and do not overlap unless they are the same mask.
pub unsafe fn cpumask_copy(dst: *mut bindings::cpumask, src: *const bindings::cpumask) {
    // SAFETY: the caller supplies valid masks; the C helper permits an unlocked source.
    unsafe { bindings::cpumask_copy(dst, src) }
}

/// The C cpumask operations of the shared `cpumask` port: the kernel crate's C helpers, which r75's
/// `kernel::cpumask` calls.
pub(crate) mod mask {
    #[cfg(CONFIG_CPUMASK_OFFSTACK)]
    pub(crate) use crate::bindings::free_cpumask_var as free;
    pub(crate) use crate::bindings::{
        __cpumask_clear_cpu as clear,
        __cpumask_set_cpu as set,
        cpumask_copy as copy,
        cpumask_empty as empty,
        cpumask_full as full,
        cpumask_setall as setall,
        cpumask_test_cpu as test,
        cpumask_weight as weight, //
    };
}

/// A `ForeignOwnable` pointer as C stores it: 6.18's `ForeignOwnable` hands out mutable pointers.
pub(crate) fn foreign_to_c(ptr: *mut c_void) -> *mut c_void {
    ptr
}

/// A pointer that C stored, as 6.18's `ForeignOwnable` takes it back (mutable).
pub(crate) fn foreign_from_c(ptr: *mut c_void) -> *mut c_void {
    ptr
}

/// The wrapped value of an `Opaque`: r75 names `Opaque::raw_get()` `Opaque::cast_into()`.
pub(crate) fn opaque_get<T>(this: *const Opaque<T>) -> *mut T {
    Opaque::cast_into(this)
}

/// An initializer from a closure, which 6.18 has in `pin_init`.
pub(crate) use pin_init::init_from_closure;

/// The marker of types that may start all zero, which 6.18 has in `pin_init`.
pub(crate) use pin_init::Zeroable;

/// The `remove` callback of a `struct platform_driver`.
macro_rules! platform_remove {
    ($drv:expr) => {
        $drv.remove
    };
}

pub(crate) use platform_remove;

/// # Safety
/// The file must be live and non-null for the lifetime of the returned path pointer.
#[inline]
pub(crate) unsafe fn file_path(file: *const raw::file) -> *const raw::path {
    // SAFETY: The live file's const path shares storage with the VFS write alias.
    unsafe { core::ptr::addr_of!((*file).__bindgen_anon_1.f_path) }
}

pub(crate) fn user_ptr(ptr: *mut c_void) -> UserPtr {
    UserPtr::from_ptr(ptr)
}

pub(crate) const fn kernel_cstr_bytes(s: &kernel::str::CStr) -> &[u8] {
    s.to_bytes_with_nul()
}

pub(crate) fn device_raw<Ctx: crate::device::DeviceContext>(
    dev: &Device<Ctx>,
) -> *mut bindings::device {
    dev.as_raw()
}

/// The `driver::Adapter` items of a bus adapter in lunar's shared sources. lunar's
/// `driver::Adapter` has no ACPI table.
macro_rules! driver_adapter_tables {
    ($of:expr) => {
        fn of_id_table() -> Option<crate::of::IdTable<Self::IdInfo>> {
            $of
        }
    };
}

pub(crate) use driver_adapter_tables;

// module_attribute made its attribute argument const on r75. sysfs_ops itself is unchanged.
pub(crate) fn module_attr<G: crate::sysfs::AttrGroup>(
    attr: bindings::attribute,
    show: bool,
    store: bool,
) -> bindings::module_attribute {
    bindings::module_attribute {
        attr,
        show: if show { Some(module_show::<G>) } else { None },
        store: if store { Some(module_store::<G>) } else { None },
        ..bindings::module_attribute::default()
    }
}

/// # Safety
/// `attr` is this T registration's live module attribute; `buf` is an exclusive sysfs page.
unsafe extern "C" fn module_show<G: crate::sysfs::AttrGroup>(
    attr: *const bindings::module_attribute,
    _: *mut bindings::module_kobject,
    buf: *mut crate::ffi::c_char,
) -> isize {
    // SAFETY: sysfs passes our per-registration attribute and an exclusive output page.
    unsafe { crate::sysfs::module_show::<G>(attr, buf) }
}

/// # Safety
/// `attr` is this T registration's live module attribute; `buf` has `count` kernel bytes.
unsafe extern "C" fn module_store<G: crate::sysfs::AttrGroup>(
    attr: *const bindings::module_attribute,
    _: *mut bindings::module_kobject,
    buf: *const crate::ffi::c_char,
    count: usize,
) -> isize {
    // SAFETY: sysfs passes our per-registration attribute and count readable kernel bytes.
    unsafe { crate::sysfs::module_store::<G>(attr, buf, count) }
}

impl crate::task::CurrentExt for kernel::task::CurrentTask {
    fn flags(&self) -> u32 {
        crate::task::CurrentExt::flags(&crate::task::current())
    }

    fn prio(&self) -> i32 {
        crate::task::CurrentExt::prio(&crate::task::current())
    }

    fn comm_eq(&self, name: &core::ffi::CStr) -> bool {
        crate::task::CurrentExt::comm_eq(&crate::task::current(), name)
    }

    fn leader_comm_eq(&self, name: &core::ffi::CStr) -> bool {
        crate::task::CurrentExt::leader_comm_eq(&crate::task::current(), name)
    }

    fn leader_oom_score_adj(&self) -> i16 {
        crate::task::CurrentExt::leader_oom_score_adj(&crate::task::current())
    }
}

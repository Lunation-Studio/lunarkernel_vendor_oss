// SPDX-License-Identifier: GPL-2.0
//
// Lunar's own: the few 6.12-specific adapters that let one source of the shared modules
// (debugfs, firmware) build against both the r73 and the r75 `kernel` crate.

use crate::ffi::c_void;
use crate::{
    bindings,
    device::Device, //
};
use kernel::{
    bindings as raw,
    str::CStr,
    uaccess::UserPtr, //
};

// The destination is exclusively writable and both masks have their full C allocation.
pub(crate) unsafe fn cpumask_copy(dst: *mut bindings::cpumask, src: *const bindings::cpumask) {
    // SAFETY: the caller supplies valid masks; the C helper permits an unlocked source.
    unsafe { bindings::shim_cpumask_copy(dst, src) }
}

/// # Safety
/// The file must be live and non-null for the lifetime of the returned path pointer.
#[inline]
pub(crate) unsafe fn file_path(file: *const raw::file) -> *const raw::path {
    // SAFETY: The caller keeps the file live while the path is in use.
    unsafe { core::ptr::addr_of!((*file).f_path) }
}

pub(crate) fn user_ptr(ptr: *mut c_void) -> UserPtr {
    ptr as usize
}

pub(crate) const fn cstr_bytes_with_nul(s: &CStr) -> &[u8] {
    s.as_bytes_with_nul()
}

#[inline]
pub(crate) const fn sysctl_name(name: &CStr) -> *const crate::ffi::c_char {
    name.as_char_ptr()
}

#[inline]
pub(crate) unsafe fn register_sysctl(
    path: *const crate::ffi::c_char,
    entries: *const bindings::ctl_table,
    len: usize,
) -> *mut bindings::ctl_table_header {
    // SAFETY: The caller supplies the path and a live table of len entries. The 6.12
    // register_sysctl_sz signature takes a mutable pointer but leaves the entries unchanged.
    unsafe { bindings::register_sysctl_sz(path, entries.cast_mut(), len) }
}

pub(crate) fn device_raw<Ctx: crate::device::DeviceContext>(
    dev: &Device<Ctx>,
) -> *mut bindings::device {
    dev.as_raw()
}

/// The `driver::Adapter` items of a bus adapter in lunar's shared sources. 6.12's lunar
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
    attr: *mut bindings::module_attribute,
    _: *mut bindings::module_kobject,
    buf: *mut crate::ffi::c_char,
) -> isize {
    // SAFETY: sysfs passes our per-registration attribute and an exclusive output page.
    unsafe { crate::sysfs::module_show::<G>(attr, buf) }
}

/// # Safety
/// `attr` is this T registration's live module attribute; `buf` has `count` kernel bytes.
unsafe extern "C" fn module_store<G: crate::sysfs::AttrGroup>(
    attr: *mut bindings::module_attribute,
    _: *mut bindings::module_kobject,
    buf: *const crate::ffi::c_char,
    count: usize,
) -> isize {
    // SAFETY: sysfs passes our per-registration attribute and count readable kernel bytes.
    unsafe { crate::sysfs::module_store::<G>(attr, buf, count) }
}

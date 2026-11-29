// SPDX-License-Identifier: GPL-2.0
//
// Lunar's own: the few 6.18-specific adapters that let one source of the shared modules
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

#[inline]
pub(crate) const fn sysctl_name(name: &CStr) -> *const crate::ffi::c_char {
    kernel::str::as_char_ptr_in_const_context(name)
}

#[inline]
pub(crate) unsafe fn register_sysctl(
    path: *const crate::ffi::c_char,
    entries: *const bindings::ctl_table,
    len: usize,
) -> *mut bindings::ctl_table_header {
    // SAFETY: The caller supplies the path and a live table of len entries.
    unsafe { bindings::register_sysctl_sz(path, entries, len) }
}

// The destination is exclusively writable and both masks have their full C allocation.
pub(crate) unsafe fn cpumask_copy(dst: *mut bindings::cpumask, src: *const bindings::cpumask) {
    // SAFETY: the caller supplies valid masks; the C helper permits an unlocked source.
    unsafe { bindings::cpumask_copy(dst, src) }
}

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

pub(crate) const fn cstr_bytes_with_nul(s: &CStr) -> &[u8] {
    s.to_bytes_with_nul()
}

// Device and Opaque are transparent wrappers around the C device.
pub(crate) fn device_raw<Ctx: crate::device::DeviceContext>(
    dev: &Device<Ctx>,
) -> *mut bindings::device {
    core::ptr::from_ref(dev).cast_mut().cast()
}

/// The `driver::Adapter` items of a bus adapter in lunar's shared sources. 6.18's
/// `kernel::driver::Adapter` also wants an ACPI table; lunar's buses have none (6.12 has no
/// ACPI support in lunar), so it is always `None`.
macro_rules! driver_adapter_tables {
    ($of:expr) => {
        fn of_id_table() -> Option<crate::of::IdTable<Self::IdInfo>> {
            $of
        }

        fn acpi_id_table() -> Option<kernel::acpi::IdTable<Self::IdInfo>> {
            None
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

    fn comm_eq(&self, name: &CStr) -> bool {
        crate::task::CurrentExt::comm_eq(&crate::task::current(), name)
    }

    fn leader_comm_eq(&self, name: &CStr) -> bool {
        crate::task::CurrentExt::leader_comm_eq(&crate::task::current(), name)
    }

    fn leader_oom_score_adj(&self) -> i16 {
        crate::task::CurrentExt::leader_oom_score_adj(&crate::task::current())
    }
}

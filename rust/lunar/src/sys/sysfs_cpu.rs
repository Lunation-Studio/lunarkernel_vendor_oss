// SPDX-License-Identifier: GPL-2.0-only

//! Resident kobjects below CPU devices, with attributes installed by `kobject_add`.

use core::{
    cell::UnsafeCell,
    ffi::CStr,
    mem::MaybeUninit,
    ptr, //
};
use kernel::{
    bindings,
    error::to_result,
    prelude::*, //
};

/// An attribute shared by every object of a resident kind.
#[repr(transparent)]
pub struct Attribute(bindings::attribute);

// SAFETY: Static sysfs descriptors are read-only and point to permanent names.
unsafe impl Sync for Attribute {}

impl Attribute {
    /// Defines the attribute's name and access mode.
    #[inline(always)]
    pub const fn new(name: &'static CStr, mode: crate::Perm) -> Self {
        // SAFETY: Static attributes need no dynamically initialized lockdep data.
        let mut attr = unsafe { MaybeUninit::<bindings::attribute>::zeroed().assume_init() };
        attr.name = name.as_ptr().cast();
        attr.mode = mode.mode();
        Self(attr)
    }

    /// Returns the C descriptor address used for sysfs dispatch.
    #[inline(always)]
    pub const fn as_ptr(&self) -> *const bindings::attribute {
        ptr::addr_of!(self.0)
    }
}

/// The default unnamed group for a resident kind.
pub struct AttributeList<const N: usize>([*mut bindings::attribute; N]);

// SAFETY: The table and the attributes it points at are permanent, read-only descriptors.
unsafe impl<const N: usize> Sync for AttributeList<N> {}

impl<const N: usize> AttributeList<N> {
    /// Lists all attributes followed by a null sentinel.
    pub const fn new<const COUNT: usize>(attrs: &'static [Attribute; COUNT]) -> Self {
        assert!(N == COUNT + 1);
        let mut pointers = [ptr::null_mut(); N];
        let mut index = 0;
        while index < COUNT {
            pointers[index] = attrs[index].as_ptr().cast_mut();
            index += 1;
        }
        Self(pointers)
    }
}

/// The attribute group installed when the CPU directory is added.
pub struct Group(bindings::attribute_group);

// SAFETY: The group points to immutable, permanent attributes.
unsafe impl Sync for Group {}

impl Group {
    /// Creates an unnamed group so files are placed directly under the directory.
    #[inline(always)]
    pub const fn new<const N: usize>(attrs: &'static AttributeList<N>) -> Self {
        // SAFETY: No optional visibility callback or group name is required.
        let mut group = unsafe { MaybeUninit::<bindings::attribute_group>::zeroed().assume_init() };
        group.attrs = attrs.0.as_ptr().cast_mut();
        Self(group)
    }
}

/// The null-terminated default groups of a resident kind.
pub struct Groups([*const bindings::attribute_group; 2]);

// SAFETY: The immutable list points to a permanent group.
unsafe impl Sync for Groups {}

impl Groups {
    /// Lists one unnamed default attribute group.
    #[inline(always)]
    pub const fn new(group: &'static Group) -> Self {
        Self([ptr::addr_of!(group.0), ptr::null()])
    }
}

/// The ktype for a directory backed by static storage.
pub struct Kind(bindings::kobj_type);

// SAFETY: The kind holds only immutable static data and callback addresses.
unsafe impl Sync for Kind {}

impl Kind {
    /// Declares a kind with the supplied sysfs dispatch functions.
    #[inline(always)]
    pub const fn new(groups: &'static Groups, ops: &'static bindings::sysfs_ops) -> Self {
        // SAFETY: Namespaces and ownership callbacks are optional.
        let mut kind = unsafe { MaybeUninit::<bindings::kobj_type>::zeroed().assume_init() };
        kind.release = Some(release);
        kind.sysfs_ops = ptr::addr_of!(*ops);
        kind.default_groups = groups.0.as_ptr().cast_mut();
        Self(kind)
    }
}

/// A CPU directory with a permanent address and no backing allocation to release.
pub struct Directory(UnsafeCell<MaybeUninit<bindings::kobject>>);

// SAFETY: Access after publication is mediated by the kobject APIs and sysfs.
unsafe impl Sync for Directory {}

impl Directory {
    /// Reserves permanent storage for a single registration attempt.
    #[inline(always)]
    pub const fn new() -> Self {
        Self(UnsafeCell::new(MaybeUninit::zeroed()))
    }

    /// Returns the stable identity used by the sysfs callbacks.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::kobject {
        self.0.get().cast()
    }

    /// Initializes the object and installs its default attributes below `parent`.
    ///
    /// # Safety
    /// Call exactly once on this object. `parent` must be the live CPU device's kobject and
    /// must remain registered until `kobject_add` takes its reference. The object, kind,
    /// descriptors and callback code must stay resident. On success the object holds its
    /// original reference for the kernel's lifetime. On failure that reference is dropped,
    /// which frees the copied name; the object must not be used again.
    #[inline(always)]
    pub unsafe fn add(
        &'static self,
        parent: *mut bindings::kobject,
        kind: &'static Kind,
        name: &CStr,
    ) -> Result {
        // SAFETY: The caller provides exclusive initialization of permanent storage and a live
        // parent. kobject_init_and_add copies the name synchronously.
        let result = to_result(unsafe {
            bindings::kobject_init_and_add(
                self.as_ptr(),
                ptr::addr_of!(kind.0).cast_mut(),
                parent,
                c"%s".as_ptr().cast(),
                name.as_ptr(),
            )
        });
        if result.is_err() {
            // SAFETY: kobject_init_and_add initialized the object before it failed, and the
            // kobject API requires the caller to drop that reference. The release callback
            // does nothing because the storage is permanent.
            unsafe { bindings::kobject_put(self.as_ptr()) };
        }
        result
    }
}

unsafe extern "C" fn release(_kobj: *mut bindings::kobject) {}

// SPDX-License-Identifier: GPL-2.0

//! CPUFreq governor attributes using the core's kobject and store serialization.

use super::Policy;
use crate::ffi::c_char;
use crate::{
    bindings,
    sysfs::SysfsBuf, //
};
use core::{
    ffi::CStr,
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::{
        self,
        NonNull, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

type Show = unsafe extern "C" fn(*mut bindings::gov_attr_set, *mut c_char) -> isize;
type Store = unsafe extern "C" fn(*mut bindings::gov_attr_set, *const c_char, usize) -> isize;

/// An attribute dispatched via the CPUFreq core's `governor_sysfs_ops`.
#[repr(transparent)]
pub struct Attribute(bindings::governor_attr);

// SAFETY: The core sysfs operations only read this descriptor after registration.
unsafe impl Sync for Attribute {}

impl Attribute {
    /// Declares an attribute with a read and a write callback and the given Unix mode.
    #[inline(always)]
    pub const fn new(name: &'static CStr, mode: crate::Perm, show: Show, store: Store) -> Self {
        // SAFETY: The attribute's extra lockdep fields can be zero for static descriptors.
        let mut attr = unsafe { MaybeUninit::<bindings::attribute>::zeroed().assume_init() };
        attr.name = name.as_ptr().cast();
        attr.mode = mode.mode();
        Self(bindings::governor_attr {
            attr,
            show: Some(show),
            store: Some(store),
        })
    }
}

/// An unnamed group and its NUL-terminated attribute pointer table.
pub struct Attributes<const N: usize>([*mut bindings::attribute; N]);

// SAFETY: The kernel reads the array and its descriptors through the sysfs registration.
unsafe impl<const N: usize> Sync for Attributes<N> {}

impl<const N: usize> Attributes<N> {
    /// Builds a table from a permanent descriptor array, including one terminator slot.
    pub const fn new<const COUNT: usize>(attrs: &'static [Attribute; COUNT]) -> Self {
        assert!(N == COUNT + 1);
        let mut pointers = [ptr::null_mut(); N];
        let mut index = 0;
        while index < COUNT {
            pointers[index] = ptr::addr_of!(attrs[index].0.attr).cast_mut();
            index += 1;
        }
        Self(pointers)
    }
}

/// The unnamed sysfs group under the governor's directory.
pub struct Group(bindings::attribute_group);

// SAFETY: The kernel reads the group after registration and the attributes are permanent.
unsafe impl Sync for Group {}

impl Group {
    /// Declares a group with the specified attributes directly under the governor directory.
    pub const fn new<const N: usize>(attrs: &'static Attributes<N>) -> Self {
        // SAFETY: All optional pointers in the C group descriptor can be NULL.
        let mut group = unsafe { MaybeUninit::<bindings::attribute_group>::zeroed().assume_init() };
        group.attrs = attrs.0.as_ptr().cast_mut();
        Self(group)
    }
}

/// A descriptor shared by all instances of a governor's tunables.
pub struct Groups([*const bindings::attribute_group; 2]);

// SAFETY: The kernel reads the group list and both entries have static lifetime.
unsafe impl Sync for Groups {}

impl Groups {
    /// Lists one unnamed group followed by the kernel's NULL terminator.
    pub const fn new(group: &'static Group) -> Self {
        Self([ptr::addr_of!(group.0), ptr::null()])
    }
}

/// Type of the governor attribute kobject.
pub struct Kind(bindings::kobj_type);

// SAFETY: The descriptor is immutable and all pointed-to data lives as long as the descriptor.
unsafe impl Sync for Kind {}

impl Kind {
    /// Uses the core's governor sysfs operations and a release callback for the backing data.
    #[inline(always)]
    pub const fn new(
        groups: &'static Groups,
        release: unsafe extern "C" fn(*mut bindings::kobject),
    ) -> Self {
        // SAFETY: All other callbacks and group lists are optional.
        let mut kind = unsafe { MaybeUninit::<bindings::kobj_type>::zeroed().assume_init() };
        kind.release = Some(release);
        kind.sysfs_ops = ptr::addr_of!(bindings::governor_sysfs_ops);
        kind.default_groups = groups.0.as_ptr().cast_mut();
        Self(kind)
    }
}

/// A live attribute set embedded in pinned governor tunables.
pub struct Set<'a>(
    NonNull<bindings::gov_attr_set>,
    PhantomData<&'a bindings::gov_attr_set>,
);

impl<'a> Set<'a> {
    /// Borrows the live or exclusively owned, uninitialized C storage of a set.
    ///
    /// # Safety
    /// The caller must serialize attach/detach and ensure the storage remains pinned and live
    /// for the borrow. Initialize it before observing it from a callback.
    #[inline]
    pub unsafe fn from_raw(raw: NonNull<bindings::gov_attr_set>) -> Self {
        Self(raw, PhantomData)
    }

    /// Initializes a new set and links its sole policy.
    ///
    /// # Safety
    /// Both structures must be uninitialized for this use, pinned and exclusively owned.
    #[inline]
    pub unsafe fn init(&self, node: *mut bindings::list_head) {
        // SAFETY: The caller owns the unregistered set and node at their permanent addresses.
        unsafe { bindings::gov_attr_set_init(self.0.as_ptr(), node) };
    }

    /// Publishes the governor's sysfs directory below the parent selected by the driver.
    /// On error the caller must drop the initial kobject reference with `put_failed`.
    ///
    /// # Safety
    /// The set must have been initialized exactly once and its backing allocation must now
    /// be owned by the kobject release callback. `policy` must be under lifecycle protection.
    /// The kind, its attribute tables, callbacks and callback code must stay resident through
    /// kobject release, including release after failed publication or delayed by
    /// `CONFIG_DEBUG_KOBJECT_RELEASE`. A loadable caller must guarantee this independently of
    /// the CPUFreq policy's module reference, which expires after governor exit.
    #[inline]
    pub unsafe fn add(&self, policy: Policy<'_>, kind: &'static Kind, name: &CStr) -> Result {
        // SAFETY: The caller provides an initialized set and transfers its backing ownership.
        unsafe {
            to_result(bindings::kobject_init_and_add(
                ptr::addr_of_mut!((*self.0.as_ptr()).kobj),
                ptr::addr_of!(kind.0).cast_mut(),
                bindings::get_governor_parent_kobj(policy.as_raw()),
                c"%s".as_ptr().cast(),
                name.as_ptr().cast::<c_char>(),
            ))
        }
    }

    /// Drops the initial kobject reference after publication failed.
    ///
    /// # Safety
    /// Must follow one failed `add`, with no other outstanding users of this set.
    #[inline]
    pub unsafe fn put_failed(self) {
        // SAFETY: The initial kobject reference is owned by the caller.
        unsafe { bindings::kobject_put(ptr::addr_of_mut!((*self.0.as_ptr()).kobj)) };
    }

    /// Detaches a policy and runs `finish` with the last set disconnected from sysfs.
    ///
    /// # Safety
    /// The node must be linked in this live set. No access through the set may follow the
    /// final put, since the kobject release can free the allocation.
    #[inline]
    pub unsafe fn detach(self, node: *mut bindings::list_head, finish: impl FnOnce()) {
        // SAFETY: The caller owns the policy membership. The extra kobject reference keeps
        // the allocation live while kobject_del drains callbacks before finish reads it.
        unsafe {
            let kobj = ptr::addr_of_mut!((*self.0.as_ptr()).kobj);
            bindings::kobject_get(kobj);
            if bindings::gov_attr_set_put(self.0.as_ptr(), node) == 0 {
                bindings::kobject_del(kobj);
                finish();
            }
            bindings::kobject_put(kobj);
        }
    }
}

/// Borrows a show callback's writable page.
///
/// # Safety
/// The page must be exclusively writable for the callback's duration.
#[inline]
pub unsafe fn output<'a>(page: *mut c_char) -> SysfsBuf<'a> {
    // SAFETY: Sysfs provides exactly the live page the caller vouches for.
    unsafe { SysfsBuf::from_raw(page.cast()) }
}

/// Borrows a store callback's text, following the C convention for any embedded NUL.
///
/// # Safety
/// `input` must be the buffer supplied by sysfs, live for the callback's duration.
#[inline]
pub unsafe fn input<'a>(input: *const c_char) -> &'a CStr {
    // SAFETY: Sysfs terminates the buffer before dispatching the store callback.
    unsafe { CStr::from_ptr(input.cast()) }
}

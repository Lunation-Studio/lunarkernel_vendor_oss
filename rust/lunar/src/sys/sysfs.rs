// SPDX-License-Identifier: GPL-2.0

//! Counted kobjects and per-registration sysfs attribute groups.
//!
//! Registration and removal require process context. Removal drains active show/store callbacks
//! before freeing their per-instance tables. Do not remove a group while holding its data locks.

use crate::bindings;
use crate::ffi::c_char;
use core::{
    fmt,
    marker::PhantomData,
    ptr::{
        self,
        NonNull, //
    }, //
};
use kernel::{
    alloc::KVec,
    error::{
        from_err_ptr,
        to_result, //
    },
    prelude::*,
    str::CStr, //
};

/// A `struct attribute` that lives outside static storage.
///
/// With lock debugging the C side would want a static lock class key from `sysfs_attr_init()`;
/// these attributes ask kernfs not to track them instead.
#[inline]
fn attribute(name: *const c_char, mode: u16) -> bindings::attribute {
    let mut attr = bindings::attribute::default();
    attr.name = name;
    attr.mode = mode;
    #[cfg(CONFIG_DEBUG_LOCK_ALLOC)]
    attr.set_ignore_lockdep(true);
    attr
}

/// A bounded text page, with `sysfs_emit` truncation and a trailing NUL.
pub struct SysfsBuf<'a> {
    bytes: &'a mut [u8],
    len: usize,
    initialized: usize,
    reported: usize,
}

#[path = "sysfs_cpu.rs"]
pub mod cpu;

impl SysfsBuf<'_> {
    /// Lifts a page supplied to a sysfs show or module-parameter get callback.
    ///
    /// # Safety
    ///
    /// `buf` must point to an exclusively writable page for the returned borrow's duration.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(buf: *mut c_char) -> SysfsBuf<'a> {
        // SAFETY: the callback's page is exclusively writable, as guaranteed by the caller.
        let bytes = unsafe { core::slice::from_raw_parts_mut(buf.cast(), kernel::page::PAGE_SIZE) };
        // Compatibility shows may report snprintf's would-have-written length.
        // Initialize the complete page so even a truncated record never exposes stale bytes.
        bytes.fill(0);
        let initialized = bytes.len();
        SysfsBuf {
            bytes,
            len: 0,
            initialized,
            reported: 0,
        }
    }

    /// Number of bytes written, excluding the trailing NUL.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no text has been written.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Replaces the final byte without changing the reported length, if any was written.
    #[inline(always)]
    pub fn replace_last(&mut self, byte: u8) {
        if self.len != 0 {
            self.bytes[self.len - 1] = byte;
        }
    }

    /// Formats text, truncating at `PAGE_SIZE - 1`, and returns the total length.
    pub fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> Result<usize> {
        fmt::write(self, args).map_err(|_| EINVAL)?;
        Ok(self.len)
    }
}

impl fmt::Write for SysfsBuf<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let n = text.len().min(self.bytes.len() - 1 - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&text.as_bytes()[..n]);
        self.len += n;
        self.bytes[self.len] = 0;
        Ok(())
    }
}

/// Parent locations. `Module` needs the builtin name because a builtin has no `THIS_MODULE`.
pub enum Parent<'a> {
    /// `/sys` itself (only as the parent of a newly created kobject).
    Root,
    /// `/sys/kernel`.
    Kernel,
    /// `/sys/kernel/mm`.
    Mm,
    /// `/sys/power`, when present.
    Power,
    /// The existing `/sys/module/<name>`; a missing builtin entry returns `ENOENT`.
    Module {
        /// The module token supplied to its init function.
        module: &'a ThisModule,
        /// Module name, also used for builtins whose module pointer is NULL.
        name: &'a CStr,
    },
    /// Another kobject retained by this abstraction.
    Kobj(&'a KObj),
    /// `/sys/fs` (`fs_kobj`, created at boot and never released).
    Fs,
}

/// Owns a kobject reference. A group takes a separate reference to its kobject.
pub struct KObj {
    ptr: NonNull<bindings::kobject>,
    module_attrs: bool,
}

// SAFETY: kobject reference operations are thread-safe; only counted references are exposed.
unsafe impl Send for KObj {}

// SAFETY: no unsynchronised mutable access to the underlying object is exposed.
unsafe impl Sync for KObj {}

impl KObj {
    /// Retains a device's kobject for notifications.
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub fn of_device(dev: &crate::device::Device) -> Self {
        // SAFETY: the device retains its initialized kobject and kobject_get takes our ref.
        let ptr = unsafe {
            NonNull::new_unchecked(bindings::kobject_get(ptr::addr_of_mut!(
                (*crate::compat::device_raw(dev)).kobj
            )))
        };
        Self {
            ptr,
            module_attrs: false,
        }
    }

    /// Emits a change uevent with one extra, terminated environment entry.
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub fn change(&self, entry: &CStr) -> Result {
        let mut env = [entry.as_char_ptr().cast_mut(), ptr::null_mut()];
        // SAFETY: the kobject is counted and the helper copies the strings synchronously.
        to_result(unsafe {
            bindings::kobject_uevent_env(
                self.ptr.as_ptr(),
                bindings::kobject_action_KOBJ_CHANGE,
                env.as_mut_ptr(),
            )
        })
    }

    /// Creates a generic kobject named `name` below `parent`.
    pub fn new(name: &CStr, parent: Parent<'_>) -> Result<Self> {
        let parent = match parent {
            Parent::Root => None,
            parent => Some(Self::from_parent(parent)?),
        };
        let raw = parent.as_ref().map_or(ptr::null_mut(), |p| p.ptr.as_ptr());
        // SAFETY: parent is held through this call; C copies name and takes its own parent ref.
        let ptr = unsafe { bindings::kobject_create_and_add(name.as_char_ptr(), raw) };
        Ok(Self {
            ptr: NonNull::new(ptr).ok_or(ENOMEM)?,
            module_attrs: false,
        })
    }

    /// Borrows an existing kernel/mm/power/module/fs kobject by taking a counted reference.
    ///
    /// Module objects use `module_attribute`, rather than assuming their ktype is generic.
    pub fn from_parent(parent: Parent<'_>) -> Result<Self> {
        let (which, module, name) = match parent {
            Parent::Root => return Err(EINVAL),
            Parent::Kernel => (1, ptr::null_mut(), ptr::null()),
            Parent::Mm => (2, ptr::null_mut(), ptr::null()),
            Parent::Power => (3, ptr::null_mut(), ptr::null()),
            Parent::Module { module, name } => (4, module.as_ptr(), name.as_char_ptr()),
            Parent::Kobj(kobj) => return Ok(kobj.clone()),
            Parent::Fs => {
                // SAFETY: fs_kobj is set at boot, before initcalls, and never released;
                // kobject_get takes the reference that the result owns.
                let raw = unsafe { bindings::kobject_get(bindings::fs_kobj) };
                return Ok(Self {
                    ptr: NonNull::new(raw).ok_or(ENOENT)?,
                    module_attrs: false,
                });
            }
        };
        // SAFETY: named parent globals are stable; the helper takes the reference it returns.
        let raw = from_err_ptr(unsafe { bindings::shim_sysfs_parent(which, module, name) })?;
        Ok(Self {
            ptr: NonNull::new(raw).ok_or(ENOENT)?,
            module_attrs: which == 4,
        })
    }
}

impl Clone for KObj {
    fn clone(&self) -> Self {
        // SAFETY: self already holds a live reference.
        unsafe { bindings::kobject_get(self.ptr.as_ptr()) };
        Self {
            ptr: self.ptr,
            module_attrs: self.module_attrs,
        }
    }
}

impl Drop for KObj {
    fn drop(&mut self) {
        // SAFETY: releases exactly the reference owned by this instance.
        unsafe { bindings::kobject_put(self.ptr.as_ptr()) };
    }
}

/// A sysfs show method for shared state.
pub type Show<T> = fn(&T, &mut SysfsBuf<'_>) -> Result<usize>;
/// A sysfs store method for shared state.
pub type Store<T> = fn(&T, &[u8]) -> Result<usize>;

/// A statically described attribute; each group registration makes its own callback table.
pub struct Attr<T: Sync + 'static> {
    /// File name, with static storage.
    pub name: &'static CStr,
    /// Unix access permissions.
    pub mode: u16,
    /// Optional show method.
    pub show: Option<Show<T>>,
    /// Optional store method; input is a kernel slice of exactly the write's length.
    pub store: Option<Store<T>>,
}

/// Description generated by [`kobj_attrs!`](crate::kobj_attrs!).
pub trait AttrGroup: 'static {
    /// Shared callback state, required to have permanent storage.
    type Data: Sync + 'static;
    /// Optional group subdirectory name.
    const NAME: Option<&'static CStr> = None;
    /// Preserve a legacy snprintf return length, bounded to the initialized page.
    const REPORT_LENGTH_VERBATIM: bool = false;
    /// Attributes instantiated separately by every [`Group::new`].
    const ATTRS: &'static [Attr<Self::Data>];

    /// Dispatches a show by its table index. Macros emit direct, typed calls.
    fn show(index: usize, data: &Self::Data, output: &mut SysfsBuf<'_>) -> Result<usize>;

    /// Dispatches a store by its table index, retaining the exact write length.
    fn store(index: usize, data: &Self::Data, input: &[u8]) -> Result<usize>;
}

#[repr(C)]
struct Instance<T: Sync + 'static> {
    kattr: bindings::kobj_attribute,
    mattr: bindings::module_attribute,
    data: &'static T,
    desc: &'static Attr<T>,
    index: usize,
}

struct Table<T: Sync + 'static> {
    items: KVec<Instance<T>>,
    attrs: KVec<*mut bindings::attribute>,
    group: bindings::attribute_group,
}

/// An installed sysfs group, retaining both its table and its kobject until removal completes.
pub struct Group<G: AttrGroup> {
    table: KBox<Table<G::Data>>,
    kobj: KObj,
    _group: PhantomData<G>,
}

// SAFETY: data is static and Sync, and removal is safe on any process-context task.
unsafe impl<G: AttrGroup> Send for Group<G> {}

// SAFETY: the immutable registration table is used under sysfs callback/removal protection.
unsafe impl<G: AttrGroup> Sync for Group<G> {}

impl<G: AttrGroup> Group<G> {
    /// Creates a separate table carrying this instance's data pointer.
    pub fn new(kobj: &KObj, data: &'static G::Data) -> Result<Self> {
        let mut table = KBox::new(
            Table {
                items: KVec::new(),
                attrs: KVec::new(),
                group: bindings::attribute_group::default(),
            },
            GFP_KERNEL,
        )?;
        table.items.reserve(G::ATTRS.len(), GFP_KERNEL)?;
        table.attrs.reserve(G::ATTRS.len() + 1, GFP_KERNEL)?;
        for (index, desc) in G::ATTRS.iter().enumerate() {
            // Keep permissions consistent with the available callbacks, including root writes.
            if desc.mode & 0o222 != 0 && desc.store.is_none() {
                return Err(EINVAL);
            }
            if desc.mode & 0o444 != 0 && desc.show.is_none() {
                return Err(EINVAL);
            }
            let attr = attribute(desc.name.as_char_ptr(), desc.mode);
            table.items.push(
                Instance {
                    kattr: bindings::kobj_attribute {
                        attr,
                        show: if desc.show.is_some() {
                            Some(kshow::<G>)
                        } else {
                            None
                        },
                        store: if desc.store.is_some() {
                            Some(kstore::<G>)
                        } else {
                            None
                        },
                    },
                    mattr: crate::compat::module_attr::<G>(
                        attr,
                        desc.show.is_some(),
                        desc.store.is_some(),
                    ),
                    data,
                    desc,
                    index,
                },
                GFP_KERNEL,
            )?;
        }
        // Items have reached their final vector addresses; no further item pushes occur.
        {
            let Table { items, attrs, .. } = &mut *table;
            for item in items {
                let attr = if kobj.module_attrs {
                    &mut item.mattr.attr
                } else {
                    &mut item.kattr.attr
                };
                attrs.push(ptr::from_mut(attr), GFP_KERNEL)?;
            }
        }
        table.attrs.push(ptr::null_mut(), GFP_KERNEL)?;
        table.group.name = G::NAME.map_or(ptr::null(), CStr::as_char_ptr);
        table.group.attrs = table.attrs.as_mut_ptr();
        let kobj = kobj.clone();
        // SAFETY: table owns all stable, terminated attribute arrays and static names/data.
        // On success Group::drop removes and drains the group before freeing any of them.
        to_result(unsafe { bindings::sysfs_create_group(kobj.ptr.as_ptr(), &table.group) })?;
        Ok(Self {
            table,
            kobj,
            _group: PhantomData,
        })
    }
}

impl<G: AttrGroup> Drop for Group<G> {
    fn drop(&mut self) {
        // SAFETY: this group was registered on this retained kobject; removal drains callbacks.
        unsafe { bindings::sysfs_remove_group(self.kobj.ptr.as_ptr(), &self.table.group) };
    }
}

// Keep each checked Rust call in its recorded body instead of duplicating it in C adapters.
#[inline(never)]
fn show<T: Sync + 'static>(item: &Instance<T>, buf: *mut c_char) -> isize {
    let run = || -> Result<usize> {
        // SAFETY: only sysfs invokes this with an exclusive output page.
        let mut buf = unsafe { SysfsBuf::from_raw(buf) };
        let len = item.desc.show.ok_or(EIO)?(item.data, &mut buf)?;
        if len > buf.len() {
            return Err(EINVAL);
        }
        Ok(len)
    };
    run().map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

#[inline(never)]
fn store<T: Sync + 'static>(item: &Instance<T>, buf: *const c_char, count: usize) -> isize {
    let run = || -> Result<usize> {
        // SAFETY: only sysfs invokes this; it guarantees count readable kernel bytes.
        let input = unsafe { core::slice::from_raw_parts(buf.cast(), count) };
        let len = item.desc.store.ok_or(EIO)?(item.data, input)?;
        if len > count {
            return Err(EINVAL);
        }
        Ok(len)
    };
    run().map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

/// Retains the concrete show target's emitted Rust ABI for the indirect-call gate.
#[doc(hidden)]
pub const fn show_record<T: Sync + 'static>(reference: Show<T>) -> crate::hooks::LocalCallRecord {
    crate::hooks::LocalCallRecord {
        function: show::<T> as *const (),
        reference: reference as *const (),
    }
}

/// Retains the concrete store target's emitted Rust ABI for the indirect-call gate.
#[doc(hidden)]
pub const fn store_record<T: Sync + 'static>(reference: Store<T>) -> crate::hooks::LocalCallRecord {
    crate::hooks::LocalCallRecord {
        function: store::<T> as *const (),
        reference: reference as *const (),
    }
}

// Static trait dispatch keeps typed Rust callbacks out of an additional indirect table.
// The only C callback pointers are the subsystem's normal show/store entry points.
fn dispatch_show<G: AttrGroup>(item: &Instance<G::Data>, buf: *mut c_char) -> isize {
    let run = || -> Result<usize> {
        // SAFETY: sysfs supplies an exclusive page while retaining this instance.
        let mut output = unsafe { SysfsBuf::from_raw(buf) };
        let len = G::show(item.index, item.data, &mut output)?;
        output.finish(len, G::REPORT_LENGTH_VERBATIM)
    };
    run().map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

fn dispatch_store<G: AttrGroup>(
    item: &Instance<G::Data>,
    buf: *const c_char,
    count: usize,
) -> isize {
    let run = || -> Result<usize> {
        // SAFETY: sysfs retains this instance and count readable kernel bytes through the call.
        let input = unsafe { core::slice::from_raw_parts(buf.cast(), count) };
        let len = G::store(item.index, item.data, input)?;
        if len > count {
            return Err(EINVAL);
        }
        Ok(len)
    };
    run().map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

/// # Safety
/// `attr` is the live kattr of an Instance<G::Data>; `buf` is an exclusive sysfs page.
unsafe extern "C" fn kshow<G: AttrGroup>(
    _: *mut bindings::kobject,
    attr: *mut bindings::kobj_attribute,
    buf: *mut c_char,
) -> isize {
    // SAFETY: kattr is the first field of our repr(C) Instance<G::Data>; sysfs protects its lifetime.
    dispatch_show::<G>(unsafe { &*attr.cast::<Instance<G::Data>>() }, buf)
}

/// # Safety
/// `attr` is the live kattr of an Instance<G::Data>; `buf` contains count readable kernel bytes.
unsafe extern "C" fn kstore<G: AttrGroup>(
    _: *mut bindings::kobject,
    attr: *mut bindings::kobj_attribute,
    buf: *const c_char,
    count: usize,
) -> isize {
    // SAFETY: kattr is the first field of our repr(C) Instance<G::Data>; sysfs protects its lifetime.
    dispatch_store::<G>(unsafe { &*attr.cast::<Instance<G::Data>>() }, buf, count)
}

/// # Safety
/// `attr` is the live mattr of an Instance<G::Data>; `buf` is an exclusive sysfs page.
pub(crate) unsafe fn module_show<G: AttrGroup>(
    attr: *const bindings::module_attribute,
    buf: *mut c_char,
) -> isize {
    // SAFETY: the branch trampoline receives the mattr field of our stable Instance<G::Data>.
    let item = unsafe {
        &*attr
            .cast::<u8>()
            .sub(core::mem::offset_of!(Instance<G::Data>, mattr))
            .cast::<Instance<G::Data>>()
    };
    dispatch_show::<G>(item, buf)
}

/// # Safety
/// `attr` is the live mattr of an Instance<G::Data>; `buf` contains count readable kernel bytes.
pub(crate) unsafe fn module_store<G: AttrGroup>(
    attr: *const bindings::module_attribute,
    buf: *const c_char,
    count: usize,
) -> isize {
    // SAFETY: the branch trampoline receives the mattr field of our stable Instance<G::Data>.
    let item = unsafe {
        &*attr
            .cast::<u8>()
            .sub(core::mem::offset_of!(Instance<G::Data>, mattr))
            .cast::<Instance<G::Data>>()
    };
    dispatch_store::<G>(item, buf, count)
}

/// Declares a typed sysfs group, with an optional `name: "subdirectory";` line.
///
/// `group Attrs for Data via (show, store) { value: rw(0), state: ro(1), }`
/// calls `show(&Data, index, output)` and, for rw rows, `store(&Data, index, input)`.
/// Both forms default to 0o664 for compatibility with existing file modes;
/// an optional second row argument overrides permissions. Use a local type alias for
/// qualified or generic data types. Literal-name declarations retain their original form.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! kobj_attrs {
    ($(#[$meta:meta])* $vis:vis permanent group $group:ident for $data:tt
     pinned($state:expr) via ($show:path, $store:path) { $($rows:tt)* }) => {
        $crate::kobj_attrs! { $(#[$meta])* $vis group $group for $data via ($show, $store) { $($rows)* } }
        impl $group {
            /// Permanent pinned, allocation-free table; C owns registration/removal.
            pub fn as_ptr() -> *const $crate::bindings::attribute_group {
                const N: usize = <$group as $crate::sysfs::AttrGroup>::ATTRS.len();
                static TABLE: $crate::sysfs::Permanent<$group, N, {N + 1}> =
                    $crate::sysfs::Permanent::new($state);
                TABLE.as_ptr()
            }
        }
    };

    ($(#[$meta:meta])* $vis:vis group $group:ident for $data:tt via ($show:path, $store:path) {
        name: $name:literal; report_length_verbatim: $verbatim:literal; $($rows:tt)*
    }) => {
        $crate::kobj_attrs!(@indexed $(#[$meta])* $vis group $group for $data via ($show, $store) [$name] [$verbatim] { $($rows)* });
    };
    ($(#[$meta:meta])* $vis:vis group $group:ident for $data:tt via ($show:path, $store:path) {
        name: $name:literal; $($rows:tt)*
    }) => {
        $crate::kobj_attrs!(@indexed $(#[$meta])* $vis group $group for $data via ($show, $store) [$name] [false] { $($rows)* });
    };
    ($(#[$meta:meta])* $vis:vis group $group:ident for $data:tt via ($show:path, $store:path) {
        report_length_verbatim: $verbatim:literal; $($rows:tt)*
    }) => {
        $crate::kobj_attrs!(@indexed $(#[$meta])* $vis group $group for $data via ($show, $store) [] [$verbatim] { $($rows)* });
    };
    ($(#[$meta:meta])* $vis:vis group $group:ident for $data:tt via ($show:path, $store:path) { $($rows:tt)* }) => {
        $crate::kobj_attrs!(@indexed $(#[$meta])* $vis group $group for $data via ($show, $store) [] [false] { $($rows)* });
    };
    (@indexed $(#[$meta:meta])* $vis:vis group $group:ident for $data:tt via ($show:path, $store:path)
     [$($name:literal)?] [$verbatim:literal] {
        $($attr:ident: $access:ident($index:expr $(, $mode:literal)?)),* $(,)?
    }) => {
        $(#[$meta])*
        $vis struct $group;
        impl $crate::sysfs::AttrGroup for $group {
            type Data = $data;
            const REPORT_LENGTH_VERBATIM: bool = $verbatim;
            $(const NAME: Option<&'static ::kernel::str::CStr> = Some(::kernel::c_str!($name));)?
            const ATTRS: &'static [$crate::sysfs::Attr<$data>] = &[
                $($crate::sysfs::Attr {
                    name: ::kernel::c_str!(stringify!($attr)),
                    mode: $crate::kobj_attrs!(@mode $access $($mode)?),
                    show: Some(|data, output| $show(data, $index, output)),
                    store: $crate::kobj_attrs!(@indexed_store $access $store, $index),
                },)*
            ];
            #[allow(unused_mut, unused_variables, reason = "an empty indexed group does not use the arguments or mutate the row counter")]
            fn show(index: usize, data: &$data, output: &mut $crate::sysfs::SysfsBuf<'_>) -> ::kernel::prelude::Result<usize> {
                let mut current = 0;
                $(if index == current { return $show(data, $index, output); } current += 1;)*
                let _ = current;
                Err(::kernel::error::code::EIO)
            }
            #[allow(unused_mut, unused_variables, reason = "an empty or read-only indexed group can leave store arguments unused")]
            fn store(index: usize, data: &$data, input: &[u8]) -> ::kernel::prelude::Result<usize> {
                let mut current = 0;
                $(if index == current { return $crate::kobj_attrs!(@indexed_call $access $store, data, $index, input); } current += 1;)*
                let _ = current;
                Err(::kernel::error::code::EIO)
            }
        }
    };
    (@mode rw) => { 0o664 };
    // Legacy read-only files retain their permission bits despite having no store.
    (@mode ro) => { 0o664 };
    (@mode $access:ident $mode:literal) => { $mode };
    (@indexed_store rw $store:path, $index:expr) => { Some(|data, input| $store(data, $index, input)) };
    (@indexed_store ro $store:path, $index:expr) => { None };
    (@indexed_call rw $store:path, $data:ident, $index:expr, $input:ident) => { $store($data, $index, $input) };
    (@indexed_call ro $store:path, $data:ident, $index:expr, $input:ident) => { Err(::kernel::error::code::EIO) };

    ($(#[$meta:meta])* $vis:vis group $group:ident for $data:ty {
        $(name: $name:literal;)?
        $($attr:literal: $mode:literal, show = $show:path $(, store = $store:path)?;)*
    }) => {
        $(#[$meta])*
        $vis struct $group;
        impl $crate::sysfs::AttrGroup for $group {
            type Data = $data;
            $(const NAME: Option<&'static ::kernel::str::CStr> = Some(::kernel::c_str!($name));)?
            const ATTRS: &'static [$crate::sysfs::Attr<$data>] = &[
                $($crate::sysfs::Attr {
                    name: ::kernel::c_str!($attr), mode: $mode, show: Some($show),
                    store: $crate::kobj_attrs!(@store $($store)?),
                },)*
            ];
            #[allow(unused_mut, unused_variables, reason = "an empty group does not use the arguments or mutate the row counter")]
            fn show(index: usize, data: &$data, output: &mut $crate::sysfs::SysfsBuf<'_>) -> ::kernel::prelude::Result<usize> {
                let mut current = 0;
                $(if index == current { return $show(data, output); } current += 1;)*
                let _ = current;
                Err(::kernel::error::code::EIO)
            }
            #[allow(unused_mut, unused_variables, reason = "a group without store callbacks can leave arguments or the counter unused")]
            fn store(index: usize, data: &$data, input: &[u8]) -> ::kernel::prelude::Result<usize> {
                let mut current = 0;
                $(if index == current { return $crate::kobj_attrs!(@call data, input; $($store)?); } current += 1;)*
                let _ = current;
                Err(::kernel::error::code::EIO)
            }
        }
    };
    (@call $data:ident, $input:ident;) => { Err(::kernel::error::code::EIO) };
    (@call $data:ident, $input:ident; $store:path) => { $store($data, $input) };
    (@store) => { None };
    (@store $store:path) => { Some($store) };
}

impl SysfsBuf<'_> {
    /// Copies arbitrary bytes, including embedded NULs, with the same page bound as formatting.
    pub fn write_bytes(&mut self, bytes: &[u8]) -> usize {
        let n = bytes.len().min(self.bytes.len() - 1 - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&bytes[..n]);
        self.len += n;
        self.bytes[self.len] = 0;
        self.len
    }
}

#[repr(C)]
struct DeviceInstance<T: Sync + 'static> {
    attr: bindings::device_attribute,
    item: Instance<T>,
}

struct DeviceTable<T: Sync + 'static> {
    items: KVec<DeviceInstance<T>>,
    attrs: KVec<*mut bindings::attribute>,
    group: bindings::attribute_group,
}

/// A group using device_attribute callbacks on a counted device kobject.
///
/// Drop removes the group and drains in-flight show/store calls before freeing the table or
/// releasing the device kobject reference. The caller must keep any module-owned callback data
/// until after Drop, and must not hold its locks during removal. Read-only attributes may retain
/// stock write mode bits: missing stores then return EIO, as device sysfs does.
pub struct DeviceGroup<G: AttrGroup> {
    table: KBox<DeviceTable<G::Data>>,
    kobj: KObj,
    _group: PhantomData<G>,
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    _owned: Option<kernel::sync::Arc<G::Data>>,
}

// SAFETY: callback data is static+Sync, tables are immutable, and removal is synchronized.
unsafe impl<G: AttrGroup> Send for DeviceGroup<G> {}

// SAFETY: notification and removal use the kernel's own synchronization and counted kobject.
unsafe impl<G: AttrGroup> Sync for DeviceGroup<G> {}

impl<G: AttrGroup> DeviceGroup<G> {
    /// Installs an independent attribute table under a device, retaining its kobject.
    pub fn new(device: &crate::device::Device, data: &'static G::Data) -> Result<Self> {
        // SAFETY: device is live for this borrow; taking its embedded kobject reference retains
        // the containing device allocation through its device_ktype release method.
        let raw = unsafe {
            bindings::kobject_get(ptr::addr_of_mut!((*crate::compat::device_raw(device)).kobj))
        };
        let kobj = KObj {
            ptr: NonNull::new(raw).ok_or(ENODEV)?,
            module_attrs: false,
        };
        let table = Self::prepare(data)?;
        // SAFETY: all table/name/data addresses are stable; failure and removal drain callbacks.
        to_result(unsafe { bindings::sysfs_create_group(kobj.ptr.as_ptr(), &table.group) })?;
        Ok(Self {
            table,
            kobj,
            _group: PhantomData,
            #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
            _owned: None,
        })
    }

    /// Installs a group over counted state rather than a permanent singleton.
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub fn new_shared(
        device: &crate::device::Device,
        data: crate::sync::Arc<G::Data>,
    ) -> Result<Self>
    where
        G::Data: Send,
    {
        // SAFETY: data stays owned through creation, and then by the group until its Drop drains
        // every sysfs call. The table never exposes the extended lifetime outside this module.
        let mut group = Self::new(device, unsafe { &*kernel::sync::Arc::as_ptr(&data) })?;
        group._owned = Some(data);
        Ok(group)
    }

    fn prepare(data: &'static G::Data) -> Result<KBox<DeviceTable<G::Data>>> {
        let mut table = KBox::new(
            DeviceTable {
                items: KVec::new(),
                attrs: KVec::new(),
                group: bindings::attribute_group::default(),
            },
            GFP_KERNEL,
        )?;
        table.items.reserve(G::ATTRS.len(), GFP_KERNEL)?;
        table.attrs.reserve(G::ATTRS.len() + 1, GFP_KERNEL)?;
        for (index, desc) in G::ATTRS.iter().enumerate() {
            let attr = attribute(desc.name.as_char_ptr(), desc.mode);
            table.items.push(
                DeviceInstance {
                    attr: bindings::device_attribute {
                        attr,
                        show: desc.show.map(|_| device_show::<G> as _),
                        store: desc.store.map(|_| device_store::<G> as _),
                    },
                    item: Instance {
                        kattr: bindings::kobj_attribute::default(),
                        mattr: bindings::module_attribute::default(),
                        data,
                        desc,
                        index,
                    },
                },
                GFP_KERNEL,
            )?;
        }
        let DeviceTable { items, attrs, .. } = &mut *table;
        for item in items {
            attrs.push(ptr::addr_of_mut!(item.attr.attr), GFP_KERNEL)?;
        }
        table.attrs.push(ptr::null_mut(), GFP_KERNEL)?;
        table.group.name = G::NAME.map_or(ptr::null(), CStr::as_char_ptr);
        table.group.attrs = table.attrs.as_mut_ptr();
        Ok(table)
    }

    /// Wakes pollers of one attribute. The retained kobject remains live even during teardown.
    pub fn notify(&self, name: &CStr) {
        // SAFETY: kobject and group are live through this borrow; both names are terminated.
        unsafe {
            bindings::sysfs_notify(
                self.kobj.ptr.as_ptr(),
                G::NAME.map_or(ptr::null(), CStr::as_char_ptr),
                name.as_char_ptr(),
            )
        };
    }
}

impl<G: AttrGroup> Group<G> {
    /// Wakes pollers of an attribute in this live registration.
    pub fn notify(&self, name: &CStr) {
        // SAFETY: group/kobject/name remain live and sysfs_notify internally synchronizes kernfs.
        unsafe {
            bindings::sysfs_notify(
                self.kobj.ptr.as_ptr(),
                G::NAME.map_or(ptr::null(), CStr::as_char_ptr),
                name.as_char_ptr(),
            )
        };
    }
}

impl<G: AttrGroup> Drop for DeviceGroup<G> {
    fn drop(&mut self) {
        // SAFETY: removes only our group, and waits for callbacks before fields are destroyed.
        unsafe { bindings::sysfs_remove_group(self.kobj.ptr.as_ptr(), &self.table.group) };
    }
}

/// # Safety
/// attr is the first field of our pinned DeviceInstance<G::Data>; buf is a sysfs output page.
unsafe extern "C" fn device_show<G: AttrGroup>(
    _: *mut bindings::device,
    attr: *mut bindings::device_attribute,
    buf: *mut c_char,
) -> isize {
    dispatch_show::<G>(
        // SAFETY: attr points to the first field of our repr(C) DeviceInstance<G::Data>, so
        // this cast preserves address and alignment. The initialized table stays immutable
        // and allocated until sysfs removal drains this callback, covering the shared borrow.
        &unsafe { &*attr.cast::<DeviceInstance<G::Data>>() }.item,
        buf,
    )
}

/// # Safety
/// attr is our DeviceInstance<G::Data>; buf contains count bytes during a protected sysfs call.
unsafe extern "C" fn device_store<G: AttrGroup>(
    _: *mut bindings::device,
    attr: *mut bindings::device_attribute,
    buf: *const c_char,
    count: usize,
) -> isize {
    dispatch_store::<G>(
        // SAFETY: attr points to the first field of our repr(C) DeviceInstance<G::Data>, so
        // this cast preserves address and alignment. The initialized table stays immutable
        // and allocated until sysfs removal drains this callback, covering the shared borrow.
        &unsafe { &*attr.cast::<DeviceInstance<G::Data>>() }.item,
        buf,
        count,
    )
}

/// Callback-local elevator token. The elevator core holds sysfs_lock and a live queue throughout
/// show/store, and removes the files before exit_sched frees elevator_data.
#[repr(transparent)]
pub struct Elevator(kernel::types::Opaque<bindings::elevator_queue>);

impl Elevator {
    /// Returns subsystem-private data for an audited module's remaining elevator FFI.
    pub fn data(&self) -> *mut crate::ffi::c_void {
        // SAFETY: core sysfs_lock retains the elevator allocation and its data through this borrow.
        unsafe { bindings::elevator_data(self.0.get()) }
    }
}

/// Typed sysfs operations for a native elevator registration.
pub trait ElevatorAttrs {
    /// Formats an attribute under the elevator core's sysfs lifetime protection.
    fn show(elevator: &Elevator, id: u32, output: &mut SysfsBuf<'_>) -> Result<usize>;

    /// Handles an exact-length input. The core appends a NUL, but parsers must use a bounded copy.
    fn store(elevator: &Elevator, id: u32, input: &[u8]) -> Result<usize>;
}

/// Immutable elevator attribute array, retained for the C elevator type's module lifetime.
#[doc(hidden)]
#[repr(transparent)]
pub struct ElevatorTable<const N: usize>(pub [bindings::elv_fs_entry; N]);

// SAFETY: the table is immutable, names are static and the elevator core drains callbacks.
unsafe impl<const N: usize> Sync for ElevatorTable<N> {}

/// # Safety
/// Core retains elevator/data under sysfs_lock, with an exclusive sysfs output page.
#[doc(hidden)]
pub unsafe fn elevator_show<T: ElevatorAttrs>(
    elevator: *mut bindings::elevator_queue,
    id: u32,
    buf: *mut c_char,
) -> isize {
    // SAFETY: only the generated C callback supplies the protected queue and output page.
    let (elevator, mut buf) = unsafe { (&*elevator.cast::<Elevator>(), SysfsBuf::from_raw(buf)) };
    T::show(elevator, id, &mut buf).map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

/// # Safety
/// Core retains elevator/data and count readable bytes through this synchronous callback.
#[doc(hidden)]
pub unsafe fn elevator_store<T: ElevatorAttrs>(
    elevator: *mut bindings::elevator_queue,
    id: u32,
    buf: *const c_char,
    count: usize,
) -> isize {
    // SAFETY: the generated callback forwards the core's protected queue and bounded input.
    let (elevator, input) = unsafe {
        (
            &*elevator.cast::<Elevator>(),
            core::slice::from_raw_parts(buf.cast(), count),
        )
    };
    T::store(elevator, id, input).map_or_else(|e| e.to_errno() as isize, |n| n as isize)
}

/// Declares a native elevator attribute table for Rust or C registration.
/// The core owns file creation/removal; callbacks and formatting use the same typed sysfs API.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! elevator_attrs {
    (static $table:ident as $symbol:literal for $ops:ty { $($name:ident: $id:literal),+ $(,)? }) => {
        #[used]
        #[export_name = $symbol]
        static $table: $crate::sysfs::ElevatorTable<{[$(stringify!($name)),+].len()+1}> = {
            $(mod $name {
                use super::*;
                pub unsafe extern "C" fn show(queue: *mut $crate::bindings::elevator_queue,
                    output: *mut $crate::ffi::c_char) -> isize {
                    // SAFETY: elevator sysfs owns queue/data/sysfs_lock and the output page.
                    unsafe { $crate::sysfs::elevator_show::<$ops>(queue, $id, output) }
                }
                pub unsafe extern "C" fn store(queue: *mut $crate::bindings::elevator_queue,
                    input: *const $crate::ffi::c_char, count: usize) -> isize {
                    // SAFETY: elevator sysfs retains queue/data and count readable bytes.
                    unsafe { $crate::sysfs::elevator_store::<$ops>(queue, $id, input, count) }
                }
            })+
            $crate::sysfs::ElevatorTable([
                $($crate::bindings::elv_fs_entry { attr: $crate::bindings::attribute {
                    name: ::kernel::c_str!(stringify!($name)).as_char_ptr(), mode: 0o644 },
                    show: Some($name::show), store: Some($name::store) },)+
                $crate::bindings::elv_fs_entry { attr: $crate::bindings::attribute {
                    name: ::core::ptr::null(), mode: 0 }, show: None, store: None },
            ])
        };
    };
}

impl<'b> SysfsBuf<'b> {
    fn finish(&mut self, reported: usize, verbatim: bool) -> Result<usize> {
        self.reported = reported;
        let bound = if verbatim { self.initialized } else { self.len };
        if reported > bound || reported > self.bytes.len() {
            return Err(EINVAL);
        }
        Ok(reported)
    }

    /// Bytes requested by the last compatibility formatter/dispatcher, distinct from len().
    pub fn reported_len(&self) -> usize {
        self.reported
    }

    /// Begins bounded snprintf-style formatting at an explicit offset. All unwritten bytes
    /// are initialized; even an offset/size beyond the page cannot write outside it.
    pub fn at<'a>(&'a mut self, offset: usize, size: usize) -> PageWriter<'a, 'b> {
        let offset = offset.min(self.bytes.len());
        let capacity = size.min(self.bytes.len() - offset);
        PageWriter {
            output: self,
            offset,
            capacity,
            written: 0,
            reported: 0,
        }
    }
}

/// Scoped, allocation-free formatter with separate copied and would-have-written lengths.
/// Raw byte pieces preserve C %s contents, including non-UTF8 task/group names.
pub struct PageWriter<'a, 'b> {
    output: &'a mut SysfsBuf<'b>,
    offset: usize,
    capacity: usize,
    written: usize,
    reported: usize,
}

impl PageWriter<'_, '_> {
    /// Appends bytes, keeping a terminating NUL whenever size is nonzero.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.reported = self.reported.saturating_add(bytes.len());
        let n = bytes
            .len()
            .min(self.capacity.saturating_sub(1 + self.written));
        let start = self.offset + self.written;
        self.output.bytes[start..start + n].copy_from_slice(&bytes[..n]);
        self.written += n;
        if self.capacity != 0 {
            self.output.bytes[self.offset + self.written] = 0;
        }
        self.output.len = self.output.len.max(self.offset + self.written);
    }

    /// Appends Rust-formatted text; scalar formatting cannot fail.
    pub fn write_fmt(&mut self, args: fmt::Arguments<'_>) {
        let _ = fmt::write(self, args);
    }

    /// snprintf's return, regardless of local truncation. Dispatcher bounds the final report.
    pub fn reported(self) -> usize {
        self.output.reported = self.offset.saturating_add(self.reported);
        self.reported
    }

    /// scnprintf's copied length, excluding the terminator.
    pub fn written(self) -> usize {
        self.written
    }
}

impl fmt::Write for PageWriter<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.write_bytes(text.as_bytes());
        Ok(())
    }
}

struct PermanentTable<T: Sync + 'static, const N: usize, const A: usize> {
    items: [core::mem::MaybeUninit<Instance<T>>; N],
    attrs: [*mut bindings::attribute; A],
    group: core::mem::MaybeUninit<bindings::attribute_group>,
}

/// Pinned static storage for callers retaining C registration ownership. No allocation occurs.
/// The module and data must remain live through removal/drain; as_ptr exposes only a raw table.
pub struct Permanent<G: AttrGroup, const N: usize, const A: usize> {
    table: core::cell::UnsafeCell<PermanentTable<G::Data, N, A>>,
    state: core::sync::atomic::AtomicU8,
    data: &'static G::Data,
}

// SAFETY: one initializing writer publishes with Release; all later access is immutable.
// C/sysfs never mutates our table and its static data is Sync.
unsafe impl<G: AttrGroup, const N: usize, const A: usize> Sync for Permanent<G, N, A> {}

impl<G: AttrGroup, const N: usize, const A: usize> Permanent<G, N, A> {
    /// Const validation prevents inconsistent modes/counts without adding runtime failure points.
    pub const fn new(data: &'static G::Data) -> Self {
        assert!(N == G::ATTRS.len() && A == N + 1);
        let mut i = 0;
        while i < N {
            let desc = &G::ATTRS[i];
            assert!(desc.mode & 0o222 == 0 || desc.store.is_some());
            assert!(desc.mode & 0o444 == 0 || desc.show.is_some());
            i += 1;
        }
        Self {
            table: core::cell::UnsafeCell::new(PermanentTable {
                items: [const { core::mem::MaybeUninit::uninit() }; N],
                attrs: [ptr::null_mut(); A],
                group: core::mem::MaybeUninit::uninit(),
            }),
            state: core::sync::atomic::AtomicU8::new(0),
            data,
        }
    }

    /// Returns a terminated table whose addresses never change, including on repeated calls.
    pub fn as_ptr(&'static self) -> *const bindings::attribute_group {
        use core::sync::atomic::Ordering;
        if self
            .state
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
            .is_ok()
        {
            // SAFETY: this CAS grants the sole writer. No pointer has yet been published;
            // items and arrays have permanent final addresses and all slots are initialized.
            unsafe {
                let table = &mut *self.table.get();
                for (i, desc) in G::ATTRS.iter().enumerate() {
                    let item = table.items[i].write(instance::<G>(self.data, i, desc.name));
                    table.attrs[i] = ptr::addr_of_mut!(item.kattr.attr);
                }
                table.group.write(bindings::attribute_group {
                    name: G::NAME.map_or(ptr::null(), CStr::as_char_ptr),
                    attrs: table.attrs.as_mut_ptr(),
                    ..bindings::attribute_group::default()
                });
            }
            self.state.store(2, Ordering::Release);
        } else {
            while self.state.load(Ordering::Acquire) != 2 {
                core::hint::spin_loop();
            }
        }
        // SAFETY: state=2 means group is fully initialized and never subsequently modified.
        unsafe { (*self.table.get()).group.as_ptr() }
    }
}

fn instance<G: AttrGroup>(
    data: &'static G::Data,
    index: usize,
    name: &'static CStr,
) -> Instance<G::Data> {
    let desc = &G::ATTRS[index];
    Instance {
        kattr: bindings::kobj_attribute {
            attr: attribute(name.as_char_ptr(), desc.mode),
            show: desc.show.map(|_| kshow::<G> as _),
            store: desc.store.map(|_| kstore::<G> as _),
        },
        mattr: bindings::module_attribute::default(),
        data,
        desc,
        index,
    }
}

/// A typed attribute with a runtime name. Pin it before C registration; its state/name must
/// remain live through sysfs removal/drain. It uses the same checked callbacks as Group.
#[repr(transparent)]
pub struct RuntimeAttr<G: AttrGroup>(Instance<G::Data>);

impl<G: AttrGroup> RuntimeAttr<G> {
    /// Creates one row from a typed group with a separately retained runtime name/state.
    pub fn new(data: &'static G::Data, index: usize, name: &'static CStr) -> Self {
        Self(instance::<G>(data, index, name))
    }

    /// The C registration pointer; taking it does not register or move the table.
    pub fn as_ptr(&self) -> *const bindings::attribute {
        ptr::addr_of!(self.0.kattr.attr)
    }

    /// Runtime name retained until removal finishes.
    pub fn name(&self) -> &'static CStr {
        // SAFETY: new requires a static CStr and never mutates this field.
        unsafe { CStr::from_char_ptr(self.0.kattr.attr.name) }
    }
}

/// Owns a null-terminated group array until a class device is unregistered.
#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
pub(crate) struct ClassGroups<G: AttrGroup> {
    _table: KBox<DeviceTable<G::Data>>,
    groups: KBox<[*const bindings::attribute_group; 2]>,
}

#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
impl<G: AttrGroup> ClassGroups<G> {
    pub(crate) fn new(data: &'static G::Data) -> Result<Self> {
        let table = DeviceGroup::<G>::prepare(data)?;
        let groups = KBox::new([&table.group as *const _, ptr::null()], GFP_KERNEL)?;
        Ok(Self {
            _table: table,
            groups,
        })
    }

    pub(crate) fn as_ptr(&self) -> *mut *const bindings::attribute_group {
        self.groups.as_ptr().cast_mut()
    }
}

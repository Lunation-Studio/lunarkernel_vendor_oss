// SPDX-License-Identifier: GPL-2.0

//! Debugfs entries whose callbacks and data remain resident until shutdown.

use crate::bindings;
#[cfg(CONFIG_DEBUG_FS)]
use crate::ffi::c_char;
use crate::prelude::Result;
#[cfg(CONFIG_DEBUG_FS)]
use crate::prelude::{
    KVec,
    ENOMEM,
    GFP_KERNEL, //
};
use core::ffi::CStr;
use core::marker::PhantomData;

/// The destination and file position of one debugfs read.
pub struct ReadAt<'a> {
    buffer: *mut crate::ffi::c_void,
    count: usize,
    position: *mut bindings::loff_t,
    _position: PhantomData<&'a mut bindings::loff_t>,
}

impl ReadAt<'_> {
    /// Copies from the given snapshot using the kernel's offset and short-copy semantics.
    #[inline]
    pub fn copy_from(self, bytes: &[u8]) -> isize {
        // SAFETY: The VFS supplies the destination and position for this call. The source
        // slice is readable for its length and the kernel helper copies it synchronously.
        unsafe {
            bindings::simple_read_from_buffer(
                self.buffer,
                self.count,
                self.position,
                bytes.as_ptr().cast(),
                bytes.len(),
            )
        }
    }
}

/// Produces the bytes of a resident read-only debugfs file on each read.
pub trait ReadBytes: 'static {
    /// Writes one snapshot to the supplied destination and returns the VFS result.
    fn read(output: ReadAt<'_>) -> isize;
}

#[cfg(CONFIG_DEBUG_FS)]
/// # Safety
/// The VFS supplies a live file position and a user buffer for this invocation.
unsafe extern "C" fn read<T: ReadBytes>(
    _: *mut bindings::file,
    buffer: *mut c_char,
    count: usize,
    position: *mut bindings::loff_t,
) -> isize {
    T::read(ReadAt {
        buffer: buffer.cast(),
        count,
        position,
        _position: PhantomData,
    })
}

#[cfg(CONFIG_DEBUG_FS)]
trait ResidentReadOps {
    const OPERATIONS: bindings::file_operations;
}

#[cfg(CONFIG_DEBUG_FS)]
impl<T: ReadBytes> ResidentReadOps for T {
    const OPERATIONS: bindings::file_operations = bindings::file_operations {
        open: Some(bindings::simple_open),
        read: Some(read::<T>),
        // SAFETY: Zero denotes NULL for the remaining pointers and zero for the flags.
        ..unsafe { core::mem::zeroed() }
    };
}

/// A debugfs directory installed for the lifetime of the kernel.
///
/// Dropping the handle leaves the directory and its children in place. Like the C API,
/// creation is best-effort and a failed parent creation also prevents child creation.
pub struct ResidentDir(#[cfg(CONFIG_DEBUG_FS)] *mut bindings::dentry);

impl ResidentDir {
    /// Creates a directory at the root or below an existing resident directory.
    #[inline]
    pub fn new(name: &CStr, parent: Option<&Self>) -> Self {
        #[cfg(CONFIG_DEBUG_FS)]
        {
            let parent = parent.map_or(core::ptr::null_mut(), |directory| directory.0);
            // SAFETY: The name is a C string. The parent is NULL, a permanent directory,
            // or an error pointer that debugfs propagates to the child.
            Self(unsafe { bindings::debugfs_create_dir(name.as_ptr().cast(), parent) })
        }
        #[cfg(not(CONFIG_DEBUG_FS))]
        Self()
    }

    /// Creates a read-only file with `simple_open` and no seek operation.
    ///
    /// # Safety
    /// The caller must keep the file operations and callback resident until shutdown.
    /// Unloadable code must use the owning, module-pinned `Dir` API.
    #[inline]
    pub unsafe fn read_only<T: ReadBytes>(&self, name: &CStr, mode: crate::Perm) {
        #[cfg(CONFIG_DEBUG_FS)]
        // SAFETY: The caller keeps the instantiated callback and fops resident.
        // The full debugfs proxy accepts an error parent and the file uses no private data.
        unsafe {
            bindings::debugfs_create_file(
                name.as_ptr().cast(),
                mode.mode() & 0o444,
                self.0,
                core::ptr::null_mut(),
                &T::OPERATIONS,
            );
        }
    }

    /// Creates a native debugfs `u32` file with the kernel's scalar read/write semantics.
    ///
    /// # Safety
    /// The pointer must be aligned, initialized writable `u32` storage until shutdown.
    /// Other access to the scalar must permit the kernel's concurrent debugfs access.
    #[inline]
    pub unsafe fn create_u32(&self, name: &CStr, mode: crate::Perm, value: *mut u32) {
        #[cfg(CONFIG_DEBUG_FS)]
        // SAFETY: The caller keeps the scalar live. The kernel accepts a C string and
        // either the resident directory or its creation error.
        unsafe {
            bindings::debugfs_create_u32(name.as_ptr().cast(), mode.mode(), self.0, value);
        }
    }
}

/// Owns all entries of a `debugfs!` declaration and removes them on drop.
pub struct Registration {
    #[cfg(CONFIG_DEBUG_FS)]
    files: KVec<OwnedEntry>,
    #[cfg(CONFIG_DEBUG_FS)]
    dir: Option<OwnedEntry>,
}

#[cfg(CONFIG_DEBUG_FS)]
struct OwnedEntry(*mut bindings::dentry);

#[cfg(CONFIG_DEBUG_FS)]
impl OwnedEntry {
    fn new(entry: *mut bindings::dentry) -> Result<Self> {
        let entry = kernel::error::from_err_ptr(entry)?;
        if entry.is_null() {
            return Err(ENOMEM);
        }
        Ok(Self(entry))
    }
}

#[cfg(CONFIG_DEBUG_FS)]
impl Drop for OwnedEntry {
    fn drop(&mut self) {
        // SAFETY: each entry has one owner. Removal drains active filesystem callbacks.
        unsafe { bindings::debugfs_remove(self.0) };
    }
}

// SAFETY: debugfs supports removal from any process context and there is one owner per entry.
unsafe impl Send for Registration {}

// SAFETY: mutation requires exclusive access. Debugfs synchronizes callback teardown.
unsafe impl Sync for Registration {}

impl Registration {
    /// Creates an empty owner and, if named, its directory.
    #[doc(hidden)]
    pub fn new(name: Option<&CStr>) -> Result<Self> {
        #[cfg(CONFIG_DEBUG_FS)]
        {
            let dir = match name {
                // SAFETY: name is a C string and a null parent selects the debugfs root.
                Some(name) => Some(OwnedEntry::new(unsafe {
                    bindings::debugfs_create_dir(name.as_ptr().cast(), core::ptr::null_mut())
                })?),
                None => None,
            };
            Ok(Self {
                files: KVec::new(),
                dir,
            })
        }
        #[cfg(not(CONFIG_DEBUG_FS))]
        Ok(Self {})
    }

    /// Adds a file whose callback is pinned by the owning module during open files.
    ///
    /// # Safety
    /// The operations must belong to the given module and the registration must be
    /// dropped before its text can disappear, including when debugfs is accessed concurrently.
    #[doc(hidden)]
    pub unsafe fn add_file<T: ReadBytes>(
        &mut self,
        name: &CStr,
        mode: crate::Perm,
        ops: &'static ReadOperations<T>,
    ) -> Result {
        #[cfg(CONFIG_DEBUG_FS)]
        {
            let parent = self.dir.as_ref().map_or(core::ptr::null_mut(), |dir| dir.0);
            // SAFETY: the owner keeps the parent live, and the caller retains the operations.
            // The read callback never reads private data and uses the full debugfs proxy.
            let entry = unsafe {
                bindings::debugfs_create_file(
                    name.as_ptr().cast(),
                    mode.mode(),
                    parent,
                    core::ptr::null_mut(),
                    &ops.ops,
                )
            };
            self.files.push(OwnedEntry::new(entry)?, GFP_KERNEL)?;
        }
        Ok(())
    }
}

/// Static operations for a `debugfs!` file.
#[doc(hidden)]
pub struct ReadOperations<T> {
    #[cfg(CONFIG_DEBUG_FS)]
    ops: bindings::file_operations,
    file: PhantomData<fn() -> T>,
}

// SAFETY: the operations are immutable and take callback-scoped VFS arguments only.
unsafe impl<T> Sync for ReadOperations<T> {}

impl<T: ReadBytes> ReadOperations<T> {
    /// Builds module-owned operations.
    ///
    /// # Safety
    /// `owner` must be the containing module, or null for a built-in declaration.
    pub const unsafe fn new(owner: *mut bindings::module) -> Self {
        Self {
            #[cfg(CONFIG_DEBUG_FS)]
            ops: bindings::file_operations {
                owner,
                ..T::OPERATIONS
            },
            file: PhantomData,
        }
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __debugfs {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         dir: [$($dir:literal)?], entries: [$(
             { name: $file:literal, ty: ($ty:ty), perm: $mode:literal, },
         )*], },)*) => {
        $crate::__debugfs!(@entries $([$($attrs)*] [$vis,] $name [$($dir)?] [$(($file $mode ($ty)))*])*) ;
    };
    (@entries $([$($attrs:tt)*] [$vis:vis,] $name:ident [$($dir:literal)?]
      [$(($file:literal $mode:literal ($ty:ty)))*])*) => {
        $($($attrs)*
        /// Declared debugfs files and their registration method.
        #[allow(non_camel_case_types, reason = "declaration names are often uppercase")]
        $vis struct $name;
        $($attrs)*
        impl $name {
            /// Registers all files in order and returns the guard that removes them.
            $vis fn register(&self) -> ::kernel::prelude::Result<$crate::debugfs::Registration> {
                #[allow(unused_mut, reason = "an empty declaration has no entries to add")]
                let mut owner = $crate::debugfs::Registration::new($crate::__debugfs!(@dir [$($dir)?]))?;
                $({
                    // SAFETY: the operations belong to the module containing this declaration.
                    static OPS: $crate::debugfs::ReadOperations<$ty> = unsafe {
                        $crate::debugfs::ReadOperations::new(crate::THIS_MODULE.as_ptr())
                    };
                    // SAFETY: the operations carry this module's owner and the guard removes
                    // the file before returning from module teardown.
                    unsafe { owner.add_file($crate::__c_str!($file), $crate::Perm::octal($mode), &OPS)?; }
                })*
                Ok(owner)
            }
        })*
    };
    (@dir []) => { None };
    (@dir [$dir:literal]) => { Some($crate::__c_str!($dir)) };
}

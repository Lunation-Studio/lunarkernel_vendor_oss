// SPDX-License-Identifier: GPL-2.0

//! Debugfs entries whose callbacks and data remain resident until shutdown.

use crate::bindings;
#[cfg(CONFIG_DEBUG_FS)]
use crate::ffi::c_char;
use core::marker::PhantomData;
use kernel::str::CStr;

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
            Self(unsafe { bindings::debugfs_create_dir(name.as_char_ptr(), parent) })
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
    pub unsafe fn read_only<T: ReadBytes>(&self, name: &CStr, mode: u16) {
        #[cfg(CONFIG_DEBUG_FS)]
        // SAFETY: The caller keeps the instantiated callback and fops resident.
        // The full debugfs proxy accepts an error parent and the file uses no private data.
        unsafe {
            bindings::debugfs_create_file(
                name.as_char_ptr(),
                mode & 0o444,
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
    pub unsafe fn create_u32(&self, name: &CStr, mode: u16, value: *mut u32) {
        #[cfg(CONFIG_DEBUG_FS)]
        // SAFETY: The caller keeps the scalar live. The kernel accepts a C string and
        // either the resident directory or its creation error.
        unsafe {
            bindings::debugfs_create_u32(name.as_char_ptr(), mode, self.0, value);
        }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! The addresses of tracepoints that vmlinux defines but does not export, for the catalogue
//! entries that name them as `(vmlinux <hook>)`.
//!
//! lunar is built into vmlinux and exports these functions, so a module that attaches one of
//! the hooks links lunar's export instead of the tracepoint. Each getter names its tracepoint
//! through the bindings: a wrong name fails the build of lunar. They are never inlined, so the
//! tracepoint symbol never reaches a module's object.

use crate::bindings;

/// `&__tracepoint_f2fs_sync_file_enter`.
#[cfg(all(CONFIG_F2FS_FS = "y", CONFIG_TRACEPOINTS))]
#[inline(never)]
pub fn f2fs_sync_file_enter() -> *mut bindings::tracepoint {
    &raw mut bindings::__tracepoint_f2fs_sync_file_enter
}

/// `&__tracepoint_f2fs_sync_file_exit`.
#[cfg(all(CONFIG_F2FS_FS = "y", CONFIG_TRACEPOINTS))]
#[inline(never)]
pub fn f2fs_sync_file_exit() -> *mut bindings::tracepoint {
    &raw mut bindings::__tracepoint_f2fs_sync_file_exit
}

/// `&__tracepoint_f2fs_gc_begin`.
#[cfg(all(CONFIG_F2FS_FS = "y", CONFIG_TRACEPOINTS))]
#[inline(never)]
pub fn f2fs_gc_begin() -> *mut bindings::tracepoint {
    &raw mut bindings::__tracepoint_f2fs_gc_begin
}

/// `&__tracepoint_f2fs_gc_end`.
#[cfg(all(CONFIG_F2FS_FS = "y", CONFIG_TRACEPOINTS))]
#[inline(never)]
pub fn f2fs_gc_end() -> *mut bindings::tracepoint {
    &raw mut bindings::__tracepoint_f2fs_gc_end
}

/// `&__tracepoint_f2fs_write_checkpoint`.
#[cfg(all(CONFIG_F2FS_FS = "y", CONFIG_TRACEPOINTS))]
#[inline(never)]
pub fn f2fs_write_checkpoint() -> *mut bindings::tracepoint {
    &raw mut bindings::__tracepoint_f2fs_write_checkpoint
}

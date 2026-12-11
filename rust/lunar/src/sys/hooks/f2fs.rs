// SPDX-License-Identifier: GPL-2.0

//! Audited f2fs trace events: fsync, garbage collection and checkpoint phases.
//!
//! vmlinux defines these tracepoints (f2fs is built in) but does not export them, so the
//! entries reach them through the getters of [`crate::hooks::tracepoints`], and a module links
//! only lunar's exports. The inode and the superblock come as their addresses, keys that are
//! never followed. The constants below are the values of the `gc_type` and `phase` arguments.

#[cfg(CONFIG_F2FS_FS = "y")]
use crate::bindings;

/// `gc_type` of `f2fs_gc_begin` for background garbage collection (`BG_GC`).
#[cfg(CONFIG_F2FS_FS = "y")]
pub const BG_GC: i32 = bindings::lunar_f2fs_LUNAR_F2FS_BG_GC as i32;

/// `gc_type` of `f2fs_gc_begin` for foreground garbage collection (`FG_GC`), which a writer
/// waits for.
#[cfg(CONFIG_F2FS_FS = "y")]
pub const FG_GC: i32 = bindings::lunar_f2fs_LUNAR_F2FS_FG_GC as i32;

#[cfg(CONFIG_F2FS_FS = "y")]
crate::branch! {
    android16_6_12 => {}
    android17_6_18 => {
        /// `phase` of `f2fs_write_checkpoint` when the checkpoint starts to block operations
        /// (`CP_PHASE_START_BLOCK_OPS`).
        pub const CP_PHASE_START_BLOCK_OPS: u16 =
            bindings::lunar_f2fs_LUNAR_F2FS_CP_PHASE_START_BLOCK_OPS as u16;

        /// `phase` of `f2fs_write_checkpoint` once operations are blocked
        /// (`CP_PHASE_FINISH_BLOCK_OPS`).
        pub const CP_PHASE_FINISH_BLOCK_OPS: u16 =
            bindings::lunar_f2fs_LUNAR_F2FS_CP_PHASE_FINISH_BLOCK_OPS as u16;

        /// `phase` of `f2fs_write_checkpoint` when the checkpoint is written
        /// (`CP_PHASE_FINISH_CHECKPOINT`).
        pub const CP_PHASE_FINISH_CHECKPOINT: u16 =
            bindings::lunar_f2fs_LUNAR_F2FS_CP_PHASE_FINISH_CHECKPOINT as u16;
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_f2fs {
    // r66/r75 include/trace/events/f2fs.h:268, r73 :259 (struct inode *inode). r66/r75
    // fs/f2fs/file.c:304, r73 :295: f2fs_do_sync_file() calls it in the syncing task, with the
    // inode held by the open file. Process context; the probe must not sleep.
    (f2fs_sync_file_enter, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $inode:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the inode is passed on as an address only.
            unsafe; [$($meta),*] $vis struct $name; normal f2fs_sync_file_enter as $id;
            data: $data: $data_ty;
            iterator: __traceiter_f2fs_sync_file_enter; tracepoint: (vmlinux f2fs_sync_file_enter);
            raw: ($inode: *mut $crate::bindings::inode);
            safe: ($inode: usize);
            valid: true;
            convert: ($inode as usize); body: $body
        }
    };
    // r66/r75 include/trace/events/f2fs.h:275, r73 :266 (struct inode *inode, int cp_reason,
    // int datasync, int ret). r66/r75 fs/f2fs/file.c:316,421, r73 :307,412: both returns of
    // f2fs_do_sync_file(), in the syncing task. Process context; the probe must not sleep.
    (f2fs_sync_file_exit, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $inode:ident, $reason:ident, $datasync:ident, $ret:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the inode is passed on as an address only; the rest are integers.
            unsafe; [$($meta),*] $vis struct $name; normal f2fs_sync_file_exit as $id;
            data: $data: $data_ty;
            iterator: __traceiter_f2fs_sync_file_exit; tracepoint: (vmlinux f2fs_sync_file_exit);
            raw: ($inode: *mut $crate::bindings::inode, $reason: $crate::ffi::c_int, $datasync: $crate::ffi::c_int, $ret: $crate::ffi::c_int);
            safe: ($inode: usize, $reason: i32, $datasync: i32, $ret: i32);
            valid: true;
            convert: ($inode as usize, $reason, $datasync, $ret); body: $body
        }
    };
    // r66/r75 include/trace/events/f2fs.h:717, r73 :708 (struct super_block *sb, int gc_type,
    // bool no_bg_gc, unsigned int nr_free_secs, long long dirty_nodes, long long dirty_dents,
    // long long dirty_imeta, unsigned int free_sec, unsigned int free_seg, int reserved_seg,
    // unsigned int prefree_seg). r66/r75 fs/f2fs/gc.c:1943, r73 :1951: f2fs_gc() calls it with
    // sbi->gc_lock held by its caller, in the collecting task or the GC thread; gc_type is
    // FG_GC or BG_GC. The probe must not sleep.
    (f2fs_gc_begin, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $sb:ident, $gc_type:ident, $no_bg_gc:ident, $free_secs:ident,
      $dirty_nodes:ident, $dirty_dents:ident, $dirty_imeta:ident, $free_sec:ident, $free_seg:ident,
      $reserved_seg:ident, $prefree_seg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the superblock is passed on as an address only; the rest are integers.
            unsafe; [$($meta),*] $vis struct $name; normal f2fs_gc_begin as $id;
            data: $data: $data_ty;
            iterator: __traceiter_f2fs_gc_begin; tracepoint: (vmlinux f2fs_gc_begin);
            raw: ($sb: *mut $crate::bindings::super_block, $gc_type: $crate::ffi::c_int, $no_bg_gc: bool,
                  $free_secs: $crate::ffi::c_uint, $dirty_nodes: $crate::ffi::c_longlong,
                  $dirty_dents: $crate::ffi::c_longlong, $dirty_imeta: $crate::ffi::c_longlong,
                  $free_sec: $crate::ffi::c_uint, $free_seg: $crate::ffi::c_uint,
                  $reserved_seg: $crate::ffi::c_int, $prefree_seg: $crate::ffi::c_uint);
            safe: ($sb: usize, $gc_type: i32, $no_bg_gc: bool, $free_secs: u32, $dirty_nodes: i64,
                   $dirty_dents: i64, $dirty_imeta: i64, $free_sec: u32, $free_seg: u32,
                   $reserved_seg: i32, $prefree_seg: u32);
            valid: true;
            convert: ($sb as usize, $gc_type, $no_bg_gc, $free_secs, $dirty_nodes, $dirty_dents,
                      $dirty_imeta, $free_sec, $free_seg, $reserved_seg, $prefree_seg); body: $body
        }
    };
    // r66/r75 include/trace/events/f2fs.h:774, r73 :765 (struct super_block *sb, int ret,
    // int seg_freed, int sec_freed, long long dirty_nodes, long long dirty_dents, long long
    // dirty_imeta, unsigned int free_sec, unsigned int free_seg, int reserved_seg, unsigned int
    // prefree_seg). r66/r75 fs/f2fs/gc.c:2070, r73 :2078: the end of f2fs_gc(), still under
    // sbi->gc_lock. The probe must not sleep.
    (f2fs_gc_end, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $sb:ident, $ret:ident, $seg_freed:ident, $sec_freed:ident,
      $dirty_nodes:ident, $dirty_dents:ident, $dirty_imeta:ident, $free_sec:ident, $free_seg:ident,
      $reserved_seg:ident, $prefree_seg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the superblock is passed on as an address only; the rest are integers.
            unsafe; [$($meta),*] $vis struct $name; normal f2fs_gc_end as $id;
            data: $data: $data_ty;
            iterator: __traceiter_f2fs_gc_end; tracepoint: (vmlinux f2fs_gc_end);
            raw: ($sb: *mut $crate::bindings::super_block, $ret: $crate::ffi::c_int,
                  $seg_freed: $crate::ffi::c_int, $sec_freed: $crate::ffi::c_int,
                  $dirty_nodes: $crate::ffi::c_longlong, $dirty_dents: $crate::ffi::c_longlong,
                  $dirty_imeta: $crate::ffi::c_longlong, $free_sec: $crate::ffi::c_uint,
                  $free_seg: $crate::ffi::c_uint, $reserved_seg: $crate::ffi::c_int,
                  $prefree_seg: $crate::ffi::c_uint);
            safe: ($sb: usize, $ret: i32, $seg_freed: i32, $sec_freed: i32, $dirty_nodes: i64,
                   $dirty_dents: i64, $dirty_imeta: i64, $free_sec: u32, $free_seg: u32,
                   $reserved_seg: i32, $prefree_seg: u32);
            valid: true;
            convert: ($sb as usize, $ret, $seg_freed, $sec_freed, $dirty_nodes, $dirty_dents,
                      $dirty_imeta, $free_sec, $free_seg, $reserved_seg, $prefree_seg); body: $body
        }
    };
    // r66/r75 include/trace/events/f2fs.h:1602 (struct super_block *sb, int reason, u16 phase).
    // r66/r75 fs/f2fs/checkpoint.c:1894,1902,1970: f2fs_write_checkpoint() calls it for the
    // phases CP_PHASE_START_BLOCK_OPS, CP_PHASE_FINISH_BLOCK_OPS and
    // CP_PHASE_FINISH_CHECKPOINT, with sbi->cp_global_sem held (by the caller for CP_RESIZE).
    // The probe must not sleep.
    // android17-6.18 only: r73 :1596 passes a message string instead of the phase.
    (f2fs_write_checkpoint, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $sb:ident, $reason:ident, $phase:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the superblock is passed on as an address only; the rest are integers.
            unsafe; [$($meta),*] $vis struct $name; normal f2fs_write_checkpoint as $id;
            data: $data: $data_ty;
            iterator: __traceiter_f2fs_write_checkpoint; tracepoint: (vmlinux f2fs_write_checkpoint);
            raw: ($sb: *mut $crate::bindings::super_block, $reason: $crate::ffi::c_int, $phase: u16);
            safe: ($sb: usize, $reason: i32, $phase: u16);
            valid: true;
            convert: ($sb as usize, $reason, $phase); body: $body
        }
    };
}

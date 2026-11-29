// SPDX-License-Identifier: GPL-2.0

//! Audited rw_semaphore hooks. The semaphore stays a raw pointer; each entry is also a
//! permanent hook (vendor_hook::Permanent).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_rwsem {
    // r66 kernel/locking/rwsem.c:1209, r73 :1121: rwsem_down_read_slowpath(), before the
    // reader sleeps.
    (android_vh_rwsem_read_wait_start, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $sem:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the semaphore passes through unchanged as a raw pointer.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_rwsem_read_wait_start as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_rwsem_read_wait_start; tracepoint: __tracepoint_android_vh_rwsem_read_wait_start;
            raw: ($sem: *mut $crate::bindings::rw_semaphore);
            safe: ($sem: *mut $crate::bindings::rw_semaphore);
            valid: true; convert: ($sem); body: $body
        }
    };
    // 6.12 only. r73 kernel/locking/rwsem.c:266-1455: each lock acquisition passes jiffies,
    // each release 0.
    (android_vh_record_rwsem_lock_starttime, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $sem:ident, $time:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the semaphore passes through unchanged as a raw pointer.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_record_rwsem_lock_starttime as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_record_rwsem_lock_starttime; tracepoint: __tracepoint_android_vh_record_rwsem_lock_starttime;
            raw: ($sem: *mut $crate::bindings::rw_semaphore, $time: $crate::ffi::c_ulong);
            safe: ($sem: *mut $crate::bindings::rw_semaphore, $time: $crate::ffi::c_ulong);
            valid: true; convert: ($sem, $time); body: $body
        }
    };
    // 6.18 only. r66 kernel/locking/rwsem.c:1553, :1577: __up_read() and __up_write(), after
    // the release.
    (android_vh_rwsem_lock_released, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $sem:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the semaphore passes through unchanged as a raw pointer.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_rwsem_lock_released as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_rwsem_lock_released; tracepoint: __tracepoint_android_vh_rwsem_lock_released;
            raw: ($sem: *mut $crate::bindings::rw_semaphore);
            safe: ($sem: *mut $crate::bindings::rw_semaphore);
            valid: true; convert: ($sem); body: $body
        }
    };
}

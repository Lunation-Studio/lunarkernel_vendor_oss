// SPDX-License-Identifier: GPL-2.0

//! Audited binder hooks. The arguments stay raw pointers: binder's types are private to the
//! driver, so the body needs its own unsafe code to use them.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_binder {
    // r66 drivers/android/binder.c:6378, r73 :6401: binder_open() passes the global proc list,
    // its mutex and the new proc. Also a permanent hook (vendor_hook::Permanent).
    (android_vh_binder_preset, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$permanent:ident)?;
     ($data:ident : &$data_ty:ty, $hhead:ident, $lock:ident, $proc:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the arguments pass through unchanged as raw pointers.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$permanent)? android_vh_binder_preset as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_binder_preset; tracepoint: __tracepoint_android_vh_binder_preset;
            raw: ($hhead: *mut $crate::bindings::hlist_head, $lock: *mut $crate::bindings::mutex, $proc: *mut $crate::bindings::binder_proc);
            safe: ($hhead: *mut $crate::bindings::hlist_head, $lock: *mut $crate::bindings::mutex, $proc: *mut $crate::bindings::binder_proc);
            valid: true; convert: ($hhead, $lock, $proc); body: $body
        }
    };
}

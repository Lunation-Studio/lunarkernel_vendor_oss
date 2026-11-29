// SPDX-License-Identifier: GPL-2.0

//! Audited workqueue hooks with callback-local borrows and write-only outputs.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_workqueue {
    // r73 kernel/workqueue.c:2815; r75:2855: worker and pool retain task/attrs; attrs are shared. Optional views preserve the legacy NULL fixture behaviour.
    (android_rvh_create_worker, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $attrs:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_create_worker as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_create_worker; tracepoint: __tracepoint_android_rvh_create_worker;
            raw: ($task: *mut $crate::bindings::task_struct, $attrs: *mut $crate::bindings::workqueue_attrs);
            safe: ($task: Option<&::kernel::task::Task>, $attrs: Option<&$crate::workqueue::WorkqueueAttrs>);
            valid: true;
            convert: (if $task.is_null() { None } else { Some(&*$task.cast::<::kernel::task::Task>()) }, if $attrs.is_null() { None } else { Some($crate::workqueue::WorkqueueAttrs::from_raw($attrs)) }); body: $body
        }
    };
    // r73 kernel/workqueue.c:5468-5469,5506; r75:5589-5590,5627.
    // ret is UNINITIALIZED, so only Out may wrap its raw pointer. skip is initialized false.
    // Both are distinct exclusive stack locals. C reads ret only when a probe sets skip=true
    // (or the normal C path assigns ret). wq_pool_mutex retains the live queue allocation.
    // NULL queue preserves legacy test fixtures.
    (android_rvh_alloc_and_link_pwqs, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $queue:ident, $ret:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_alloc_and_link_pwqs as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_alloc_and_link_pwqs; tracepoint: __tracepoint_android_rvh_alloc_and_link_pwqs;
            raw: ($queue: *mut $crate::bindings::workqueue_struct, $ret: *mut i32, $skip: *mut bool);
            safe: ($queue: Option<&$crate::workqueue::LockedWorkqueue>, $ret: $crate::hooks::Out<'_, i32>, $skip: &mut bool);
            valid: !$ret.is_null() && !$skip.is_null();
            convert: (if $queue.is_null() { None } else { Some($crate::workqueue::LockedWorkqueue::from_raw($queue)) }, $crate::hooks::Out::from_raw($ret), &mut *$skip); body: $body
        }
    };
}

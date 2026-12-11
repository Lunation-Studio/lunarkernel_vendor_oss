// SPDX-License-Identifier: GPL-2.0

//! Audited mutex hooks (kernel/locking/mutex.c), for r73.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_mutex {
    // r73 kernel/locking/mutex.c:204, in __mutex_add_waiter(), called from
    // __mutex_lock_common() (mutex.c:658) and, for ww_mutex, through __ww_waiter_add()
    // (ww_mutex.h:58, from __ww_mutex_add_waiter() at mutex.c:664). Both run with preemption
    // off (mutex.c:621) and lock->wait_lock held with IRQs off (mutex.c:637). waiter is the
    // locking task's stack waiter, not linked yet; list is the position in lock->wait_list
    // where C links it unless the hook did. already_on_list is a stack local, false at
    // mutex.c:197. Setting it without linking waiter makes C later unlink an uninitialized
    // list node, so it is raw like the C list pointers: a body that reorders waiters does
    // both in a feature's `ffi/` code. Do not sleep or take another lock.
    (android_vh_alter_mutex_list_add, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $lock:ident, $waiter:ident, $list:ident, $already_on_list:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: pointers passed through unchanged.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_alter_mutex_list_add as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_alter_mutex_list_add; tracepoint: __tracepoint_android_vh_alter_mutex_list_add;
            raw: ($lock: *mut $crate::bindings::mutex, $waiter: *mut $crate::bindings::mutex_waiter,
                  $list: *mut $crate::bindings::list_head, $already_on_list: *mut bool);
            safe: ($lock: *mut $crate::bindings::mutex, $waiter: *mut $crate::bindings::mutex_waiter,
                   $list: *mut $crate::bindings::list_head, $already_on_list: *mut bool);
            valid: true;
            convert: ($lock, $waiter, $list, $already_on_list); body: $body
        }
    };
}

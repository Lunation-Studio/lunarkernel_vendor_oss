// SPDX-License-Identifier: GPL-2.0

//! Audited block-layer hooks for delaying hardware queue runs and kicking requeue work.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_block {
    // r73 block/blk-mq.c:2335,2340; r75:2345,2350. skip is initialized false.
    // hctx run_work is cancelled before hctx teardown; skip is exclusive stack storage.
    (android_vh_blk_mq_delay_run_hw_queue, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident, $hctx:ident, $delay:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_blk_mq_delay_run_hw_queue as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_blk_mq_delay_run_hw_queue; tracepoint: __tracepoint_android_vh_blk_mq_delay_run_hw_queue;
            raw: ($cpu: i32, $hctx: *mut $crate::bindings::blk_mq_hw_ctx, $delay: $crate::ffi::c_ulong, $skip: *mut bool);
            safe: ($cpu: i32, $hctx: &$crate::workqueue::HardwareContext, $delay: $crate::ffi::c_ulong, $skip: &mut bool);
            valid: !$hctx.is_null() && !$skip.is_null();
            convert: ($cpu, $crate::workqueue::HardwareContext::from_raw($hctx), $delay, &mut *$skip); body: $body
        }
    };
    // r73 block/blk-mq.c:1611,1613,1624,1626; r75:1624,1626,1637,1639.
    // Both callers initialize skip=false; queue owns requeue_work until cancellation.
    // skip is exclusively borrowed from the caller stack.
    (android_vh_blk_mq_kick_requeue_list, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $queue:ident, $delay:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_blk_mq_kick_requeue_list as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_blk_mq_kick_requeue_list; tracepoint: __tracepoint_android_vh_blk_mq_kick_requeue_list;
            raw: ($queue: *mut $crate::bindings::request_queue, $delay: $crate::ffi::c_ulong, $skip: *mut bool);
            safe: ($queue: &$crate::workqueue::RequestQueue, $delay: $crate::ffi::c_ulong, $skip: &mut bool);
            valid: !$queue.is_null() && !$skip.is_null();
            convert: ($crate::workqueue::RequestQueue::from_raw($queue), $delay, &mut *$skip); body: $body
        }
    };
}

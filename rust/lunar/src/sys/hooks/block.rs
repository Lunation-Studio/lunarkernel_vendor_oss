// SPDX-License-Identifier: GPL-2.0

//! Audited block-layer hooks for delaying hardware queue runs and kicking requeue work, and the
//! block trace events of a bio's and a request's life.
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
    // The block_bio_queue trace event: r66/r75 include/trace/events/block.h:391, r73 :406
    // (struct bio *bio). r66/r75 block/blk-core.c:745, r73 :736: submit_bio_noacct_nocheck()
    // calls it once for a bio that its submitter keeps until the bio completes; the bio is live
    // for the call. Any context that may submit I/O: only non-sleeping work.
    (block_bio_queue, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $bio:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the bio live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_bio_queue as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_bio_queue; tracepoint: __tracepoint_block_bio_queue;
            raw: ($bio: *mut $crate::bindings::bio);
            safe: ($bio: $crate::block::Bio<'_>);
            valid: !$bio.is_null();
            convert: ($crate::block::Bio::from_raw($bio)); body: $body
        }
    };
    // The block_getrq trace event: r66/r75 include/trace/events/block.h:402, r73 :417
    // (struct bio *bio, documented "can be NULL"). r66/r75 block/blk-mq.c:3275, r73 :3211:
    // blk_mq_submit_bio() calls it after allocating the request for the bio, which the
    // submitter keeps live. A NULL bio is passed on as None.
    (block_getrq, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $bio:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps a non-NULL bio live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_getrq as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_getrq; tracepoint: __tracepoint_block_getrq;
            raw: ($bio: *mut $crate::bindings::bio);
            safe: ($bio: Option<$crate::block::Bio<'_>>);
            valid: true;
            convert: (if $bio.is_null() { None } else { Some($crate::block::Bio::from_raw($bio)) }); body: $body
        }
    };
    // The block_rq_insert trace event: r66/r75 include/trace/events/block.h:238, r73 :238
    // (struct request *rq). r66/r75 block/blk-mq.c:2646,2722, r73 :2636,2712 and the
    // elevators' insert_requests (r73 block/mq-deadline.c:684, block/kyber-iosched.c:598,
    // block/bfq-iosched.c:6273) call it for a request that the queue owns, before it is queued;
    // the request is live for the call. Only non-sleeping work.
    (block_rq_insert, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the request live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_rq_insert as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_rq_insert; tracepoint: __tracepoint_block_rq_insert;
            raw: ($rq: *mut $crate::bindings::request);
            safe: ($rq: $crate::block::Request<'_>);
            valid: !$rq.is_null();
            convert: ($crate::block::Request::from_raw($rq)); body: $body
        }
    };
    // The block_rq_issue trace event: r66/r75 include/trace/events/block.h:252, r73 :252
    // (struct request *rq). r66/r75 block/blk-mq.c:1358, r73 :1345: blk_mq_start_request(),
    // called by the driver that owns the request. Only non-sleeping work.
    (block_rq_issue, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the request live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_rq_issue as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_rq_issue; tracepoint: __tracepoint_block_rq_issue;
            raw: ($rq: *mut $crate::bindings::request);
            safe: ($rq: $crate::block::Request<'_>);
            valid: !$rq.is_null();
            convert: ($crate::block::Request::from_raw($rq)); body: $body
        }
    };
    // The block_rq_complete trace event: r66/r75 include/trace/events/block.h:167, r73 :167
    // (struct request *rq, blk_status_t error, unsigned int nr_bytes). r66/r75
    // block/blk-mq.c:877,947, r73 :898,968: blk_complete_request() and blk_update_request(),
    // in the completion context (often hard or soft interrupt) of the driver that owns the
    // request, before its bios are ended. Only non-sleeping, IRQ-safe work.
    (block_rq_complete, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $error:ident, $bytes:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the request live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_rq_complete as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_rq_complete; tracepoint: __tracepoint_block_rq_complete;
            raw: ($rq: *mut $crate::bindings::request, $error: $crate::bindings::blk_status_t, $bytes: $crate::ffi::c_uint);
            safe: ($rq: $crate::block::Request<'_>, $error: u8, $bytes: u32);
            valid: !$rq.is_null();
            convert: ($crate::block::Request::from_raw($rq), $error, $bytes); body: $body
        }
    };
    // The block_bio_complete trace event: r66/r75 include/trace/events/block.h:307, r73 :307
    // (struct request_queue *q, struct bio *bio). r66/r75 block/bio.c:1645, r73 :1524:
    // bio_endio() calls it for a traced bio with a block device, with q = bdev_get_queue(),
    // before the bio's end_io; often in interrupt context. Only non-sleeping, IRQ-safe work.
    (block_bio_complete, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $queue:ident, $bio:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the queue and the bio live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal block_bio_complete as $id;
            data: $data: $data_ty;
            iterator: __traceiter_block_bio_complete; tracepoint: __tracepoint_block_bio_complete;
            raw: ($queue: *mut $crate::bindings::request_queue, $bio: *mut $crate::bindings::bio);
            safe: ($queue: $crate::block::Queue<'_>, $bio: $crate::block::Bio<'_>);
            valid: !$queue.is_null() && !$bio.is_null();
            convert: ($crate::block::Queue::from_raw($queue), $crate::block::Bio::from_raw($bio)); body: $body
        }
    };
}

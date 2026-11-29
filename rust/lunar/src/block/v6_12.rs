// SPDX-License-Identifier: GPL-2.0

//! r73 allocates the elevator in init_sched and updates depth per hardware context.

use crate::bindings;
use crate::block::{
    HardwareContext,
    Queue, //
};

pub(crate) type Init = bindings::elevator_type;
pub(crate) type Depth = bindings::blk_mq_hw_ctx;
pub(crate) const OWNS_FAILED_INIT: bool = true;

pub(crate) unsafe fn init(
    q: *mut bindings::request_queue,
    ty: *mut Init,
) -> *mut bindings::elevator_queue {
    // SAFETY: blk_mq_init_sched supplies its live queue and a pinned elevator type.
    unsafe { bindings::elevator_alloc(q, ty) }
}

pub(crate) unsafe fn depth<'a>(raw: *mut Depth) -> (Queue<'a>, Option<HardwareContext<'a>>) {
    // SAFETY: r73's depth_updated callback supplies a live hctx with scheduler tags installed.
    let hctx = unsafe { HardwareContext::from_raw(raw) };
    (hctx.queue(), Some(hctx))
}

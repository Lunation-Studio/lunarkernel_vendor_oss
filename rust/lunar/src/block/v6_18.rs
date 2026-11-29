// SPDX-License-Identifier: GPL-2.0

//! r75 owns the init_sched elevator reference and reports depth changes per queue.

use crate::bindings;
use crate::block::{
    HardwareContext,
    Queue, //
};

pub(crate) type Init = bindings::elevator_queue;
pub(crate) type Depth = bindings::request_queue;
pub(crate) const OWNS_FAILED_INIT: bool = false;

pub(crate) unsafe fn init(_: *mut bindings::request_queue, elevator: *mut Init) -> *mut Init {
    elevator
}

pub(crate) unsafe fn depth<'a>(raw: *mut Depth) -> (Queue<'a>, Option<HardwareContext<'a>>) {
    // SAFETY: r75 updates the depth before invoking depth_updated on the live, quiesced queue.
    (unsafe { Queue::from_raw(raw) }, None)
}

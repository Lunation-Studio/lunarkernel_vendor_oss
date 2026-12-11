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

impl Queue<'_> {
    /// Sets the minimum shallow depth of the scheduler tags of every hardware context of the
    /// queue (C `blk_mq_set_min_shallow_depth()`).
    ///
    /// # Safety
    /// The core has installed the scheduler tags of every hardware context and excludes their
    /// reallocation, as during `depth_updated`.
    #[inline]
    pub unsafe fn set_min_shallow_depth(self, depth: u32) {
        // SAFETY: the caller guarantees installed, stable scheduler tags.
        unsafe { bindings::block_set_min_shallow_depth(self.as_ptr(), depth) };
    }
}

/// Whether `opf` is a synchronous read (C `blk_mq_is_sync_read()`).
#[inline]
pub fn is_sync_read(opf: u32) -> bool {
    // SAFETY: the helper only tests the operation bits of its argument.
    unsafe { bindings::block_is_sync_read(opf) }
}

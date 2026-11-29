// SPDX-License-Identifier: GPL-2.0-only
//! Intrusive request operations, serialized by the scheduler's existing lock.

use core::{
    cell::UnsafeCell,
    ptr::{
        self,
        addr_of,
        addr_of_mut, //
    }, //
};
use lunar::ffi::c_void;
use lunar::{
    bindings::{
        self,
        list_head,
        rb_node,
        rb_root,
        request, //
    },
    block::Request, //
};

#[expect(
    improper_ctypes,
    reason = "native r66 prototypes pass the bindgen request and queue types only by pointer"
)]
extern "C" {
    pub(super) fn blk_mq_sched_try_insert_merge(
        queue: *mut bindings::request_queue,
        rq: *mut request,
        free: *mut list_head,
    ) -> bool;
    pub(super) fn blk_mq_sched_try_merge(
        queue: *mut bindings::request_queue,
        bio: *mut bindings::bio,
        segments: u32,
        free: *mut *mut request,
    ) -> bool;
    pub(super) fn elv_bio_merge_ok(rq: *mut request, bio: *mut bindings::bio) -> bool;
    pub(super) fn elv_rb_add(root: *mut rb_root, rq: *mut request);
    pub(super) fn elv_rb_del(root: *mut rb_root, rq: *mut request);
    pub(super) fn elv_rb_find(root: *mut rb_root, sector: u64) -> *mut request;
    pub(super) fn elv_rqhash_add(queue: *mut bindings::request_queue, rq: *mut request);
    pub(super) fn elv_rqhash_del(queue: *mut bindings::request_queue, rq: *mut request);
}

pub(super) const EMPTY_LIST: UnsafeCell<list_head> = UnsafeCell::new(list_head {
    next: ptr::null_mut(),
    prev: ptr::null_mut(),
});

pub(super) const EMPTY_TREE: UnsafeCell<rb_root> = UnsafeCell::new(rb_root {
    rb_node: ptr::null_mut(),
});

/// Initialize a list only after its storage is pinned and before exposing it to other CPUs.
#[inline(always)]
pub(super) unsafe fn list_init(list: *mut list_head) {
    // SAFETY: unpublished, exclusive storage; writes are at the list's final address.
    unsafe {
        list.write(list_head {
            next: list,
            prev: list,
        })
    };
}

/// The caller owns the initialized list or holds the scheduler lock.
#[inline(always)]
pub(super) unsafe fn list_first(list: *mut list_head) -> *mut request {
    // SAFETY: the list is initialized and not mutated during the read; non-head links are requests.
    unsafe {
        let first = addr_of!((*list).next).read_volatile();
        if first == list {
            ptr::null_mut()
        } else {
            first
                .byte_sub(core::mem::offset_of!(request, __bindgen_anon_1))
                .cast()
        }
    }
}

/// The live request must be in the list-link phase of its queuelist/rq_next union.
#[inline(always)]
pub(super) unsafe fn link(rq: *mut request) -> *mut list_head {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { addr_of_mut!((*rq).__bindgen_anon_1.queuelist) }
}

/// The caller holds exclusive mutation rights to the request's list links.
#[inline(always)]
pub(super) unsafe fn linked(rq: *mut request) -> bool {
    // SAFETY: request-owned queuelist is initialized and its next pointer is stable.
    unsafe {
        let node = link(rq);
        addr_of!((*node).next).read_volatile() != node
    }
}

/// This request is in the scheduler RB phase, with a valid or cleared node.
#[inline(always)]
pub(super) unsafe fn rb_link(rq: *mut request) -> *mut rb_node {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { addr_of_mut!((*rq).__bindgen_anon_3.rb_node) }
}

/// The node is embedded in a live request retained by the locked tree.
#[inline(always)]
pub(super) unsafe fn node_request(node: *mut rb_node) -> *mut request {
    // SAFETY: the offset is from the target binding for the rb_node union.
    unsafe {
        node.byte_sub(core::mem::offset_of!(request, __bindgen_anon_3))
            .cast()
    }
}

/// The scheduler lock protects the initialized or cleared RB node.
#[inline(always)]
pub(super) unsafe fn in_tree(rq: *mut request) -> bool {
    // SAFETY: RB_EMPTY_NODE compares the parent/color word to the node address.
    unsafe {
        let node = rb_link(rq);
        (*node).__rb_parent_color != node as _
    }
}

/// Borrows a request in the locked, live scheduler phase.
#[inline(always)]
pub(super) unsafe fn view<'a>(rq: *mut request) -> Request<'a> {
    // SAFETY: caller retains the non-null request and serializes mutations to its block fields.
    unsafe { Request::from_raw(rq) }
}

/// The caller retains this prepared request and its phase's private slot access.
#[inline(always)]
pub(super) unsafe fn private<const SLOT: usize>(rq: *mut request) -> *mut c_void {
    // SAFETY: compile-time slot, initialized by prepare and retained to finish.
    unsafe { (*rq).elv.priv_[SLOT] }
}

/// The caller owns these slots or holds the scheduler lock before request dispatch.
#[inline(always)]
pub(super) unsafe fn set_private<const SLOT: usize>(rq: *mut request, value: *mut c_void) {
    // SAFETY: this compile-time slot is writable in the caller's request phase.
    unsafe { (*rq).elv.priv_[SLOT] = value };
}

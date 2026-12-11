// SPDX-License-Identifier: GPL-2.0
//! r73 elevator, blkcg and intrusive request bridges, and the optional extension hooks of
//! cpq_oem_hooks.h.
#![allow(unsafe_code)]

use core::{
    cell::UnsafeCell,
    mem::{
        align_of,
        size_of, //
    },
    ptr::{
        self,
        NonNull, //
    }, //
};

use lunar::ffi::c_void;

use lunar::{
    bindings::{
        self,
        blk_mq_sched_try_insert_merge,
        blk_mq_sched_try_merge,
        elv_bio_merge_ok,
        elv_rb_add,
        elv_rb_del,
        elv_rb_find,
        elv_rqhash_add,
        elv_rqhash_del, //
    },
    block::Request,
    prelude::*, //
};

#[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
use crate::LEVELS;

pub(super) use cgroup::{
    cpuset_name,
    register_policy, //
};

pub(super) use scheduler::{
    register_elevator,
    Ops, //
};

#[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
use layout::{
    cpq_oem_start,
    cpq_oem_stop,
    cpq_oem_task_level, //
};

use layout::{
    RQ_LIST,
    RQ_RB, //
};

mod cgroup;
mod layout;
mod scheduler;

const EMPTY_LIST: UnsafeCell<bindings::list_head> = UnsafeCell::new(bindings::list_head {
    next: ptr::null_mut(),
    prev: ptr::null_mut(),
});

const EMPTY_TREE: UnsafeCell<bindings::rb_root> = UnsafeCell::new(bindings::rb_root {
    rb_node: ptr::null_mut(),
});

/// A started extension, stopped when dropped.
pub(crate) struct Extension(());

impl Extension {
    pub(crate) fn start() -> Result<Self> {
        #[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
        // SAFETY: module init calls this once, before any queue or policy callback.
        lunar::error::to_result(unsafe { cpq_oem_start() })?;
        Ok(Self(()))
    }
}

impl Drop for Extension {
    fn drop(&mut self) {
        #[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
        // SAFETY: start succeeded once, and the elevator and policy are unregistered.
        unsafe {
            cpq_oem_stop()
        };
    }
}

struct Unlock(*mut bindings::raw_spinlock_t, usize);

impl Drop for Unlock {
    fn drop(&mut self) {
        // SAFETY: this stack-local guard holds the saved flags for this acquisition.
        unsafe { bindings::_raw_spin_unlock_irqrestore(self.0, self.1 as _) };
    }
}

/// # Safety
/// The flags permit allocation in the current kernel context. The live `T` must be dropped
/// and freed exactly once using `free`, after all callback borrows have drained.
unsafe fn allocate<T>(value: T, flags: u32, node: i32) -> Option<NonNull<T>> {
    assert!(size_of::<T>() != 0 && align_of::<T>() <= bindings::PAGE_SIZE as usize);
    // SAFETY: the caller supplies the GFP context; kmalloc aligns this size for the given T.
    let raw = unsafe { bindings::block_zalloc(size_of::<T>(), flags, node) }.cast::<T>();
    let ptr = NonNull::new(raw)?;
    // SAFETY: the new allocation is aligned and exclusive and no client has seen it yet.
    unsafe { raw.write(value) };
    Some(ptr)
}

/// # Safety
/// This is the exclusively owned live allocation returned by `allocate`.
unsafe fn free<T>(ptr: NonNull<T>) {
    // SAFETY: the caller transfers the allocation and has drained all references to it.
    unsafe {
        ptr.as_ptr().drop_in_place();
        bindings::kfree(ptr.as_ptr().cast());
    }
}

/// # Safety
/// The lock is initialized, pinned and unlocked on this CPU; the closure must not sleep.
#[inline(always)]
unsafe fn with_lock<T>(lock: *mut bindings::raw_spinlock_t, f: impl FnOnce() -> T) -> T {
    // SAFETY: the caller retains the initialized lock through the closure and guard drop.
    let _guard = Unlock(lock, unsafe { bindings::_raw_spin_lock_irqsave(lock) }
        as usize);
    f()
}

#[inline]
fn now() -> u64 {
    // SAFETY: jiffies is the kernel's live unsigned-long counter; the C read is volatile.
    unsafe { core::ptr::addr_of!(bindings::jiffies).read_volatile() as u64 }
}

pub(crate) fn ms_to_ticks(value: u32) -> u64 {
    // SAFETY: the helper accepts all unsigned millisecond values.
    unsafe { bindings::__msecs_to_jiffies(value) as u64 }
}

pub(crate) fn ticks_to_ms(value: u64) -> u32 {
    // SAFETY: the helper accepts all unsigned tick values.
    unsafe { bindings::jiffies_to_msecs(value as _) }
}

/// The level the extension gives the current task, in atomic context.
#[inline]
fn task_level() -> Option<usize> {
    #[cfg(CONFIG_LUNAR_XIAOMI_BLOCK_CPQ_OEM_HOOKS)]
    {
        // SAFETY: the hook reads the live current task synchronously.
        let level = unsafe { cpq_oem_task_level(lunar::task::current().as_ptr()) };
        if let Ok(level) = usize::try_from(level) {
            if level < LEVELS {
                return Some(level);
            }
        }
    }
    None
}

/// Initialize a list only after its storage is pinned and before exposing it to other CPUs.
#[inline(always)]
unsafe fn list_init(list: *mut bindings::list_head) {
    // SAFETY: unpublished, exclusive storage; writes are at the list's final address.
    unsafe {
        list.write(bindings::list_head {
            next: list,
            prev: list,
        })
    };
}

/// The caller owns the initialized list or holds the scheduler lock.
#[inline(always)]
unsafe fn list_first(list: *mut bindings::list_head) -> *mut bindings::request {
    // SAFETY: the list is initialized and not mutated during the read; non-head links are requests.
    unsafe {
        let first = ptr::addr_of!((*list).next).read_volatile();
        if first == list {
            ptr::null_mut()
        } else {
            first.byte_sub(RQ_LIST).cast()
        }
    }
}

/// The live request must be in the list-link phase of its queuelist/rq_next union.
#[inline(always)]
unsafe fn link(rq: *mut bindings::request) -> *mut bindings::list_head {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { ptr::addr_of_mut!((*rq).__bindgen_anon_1.queuelist) }
}

/// The caller holds exclusive mutation rights to the request's list links.
#[inline(always)]
unsafe fn linked(rq: *mut bindings::request) -> bool {
    // SAFETY: request-owned queuelist is initialized and its next pointer is stable.
    unsafe {
        let node = link(rq);
        ptr::addr_of!((*node).next).read_volatile() != node
    }
}

/// This request is in the scheduler RB phase, with a valid or cleared node.
#[inline(always)]
unsafe fn rb_link(rq: *mut bindings::request) -> *mut bindings::rb_node {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { ptr::addr_of_mut!((*rq).__bindgen_anon_3.rb_node) }
}

/// The node is embedded in a live request retained by the locked tree.
#[inline(always)]
unsafe fn node_request(node: *mut bindings::rb_node) -> *mut bindings::request {
    // SAFETY: RQ_RB is checked against offsetof(request, rb_node).
    unsafe { node.byte_sub(RQ_RB).cast() }
}

/// The scheduler lock protects the initialized or cleared RB node.
#[inline(always)]
unsafe fn in_tree(rq: *mut bindings::request) -> bool {
    // SAFETY: RB_EMPTY_NODE compares the parent/color word to the node address.
    unsafe {
        let node = rb_link(rq);
        (*node).__rb_parent_color != node as _
    }
}

/// The scheduler lock protects this node, no longer reachable from any tree.
#[inline(always)]
unsafe fn clear_tree(rq: *mut bindings::request) {
    // SAFETY: implements RB_CLEAR_NODE; the caller owns the detached node.
    unsafe {
        let node = rb_link(rq);
        (*node).__rb_parent_color = node as _;
    }
}

/// Borrows a request in the locked, live scheduler phase.
#[inline(always)]
unsafe fn view<'a>(rq: *mut bindings::request) -> Request<'a> {
    // SAFETY: caller retains the non-null request and serializes mutations to its block fields.
    unsafe { Request::from_raw(rq) }
}

/// The caller retains this prepared request and its phase's private slot access.
#[inline(always)]
unsafe fn private<const SLOT: usize>(rq: *mut bindings::request) -> *mut c_void {
    // SAFETY: compile-time slot, initialized by prepare and retained to finish.
    unsafe { (*rq).elv.priv_[SLOT] }
}

/// The caller owns these slots or holds the scheduler lock before request dispatch.
#[inline(always)]
unsafe fn set_private<const SLOT: usize>(rq: *mut bindings::request, value: *mut c_void) {
    // SAFETY: this compile-time slot is writable in the caller's request phase.
    unsafe { (*rq).elv.priv_[SLOT] = value };
}

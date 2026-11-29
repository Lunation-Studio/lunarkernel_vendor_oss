// SPDX-License-Identifier: GPL-2.0
//! Private Binder views from the pinned ACK header, used only under kernel locks or pins.
#![allow(unsafe_code)]

use core::mem::offset_of;
use core::ptr::{
    self,
    addr_of,
    addr_of_mut, //
};
use lunar::bindings::{
    _raw_spin_lock,
    _raw_spin_unlock,
    binder_transaction_data,
    hlist_head,
    list_head,
    raw_spinlock_t,
    rb_first,
    rb_next, //
};
use lunar::ffi::c_void;

use crate::ffi::binder_bindings::*;

// The list walks below cast a list link to its owner, so both links must be first fields.
const _: () = {
    assert!(offset_of!(binder_proc, proc_node) == 0);
    assert!(offset_of!(binder_work, entry) == 0);
};

/// # Safety
/// The matching Binder global mutex must protect the supplied list head.
pub(super) unsafe fn bg_proc_first(head: *mut c_void) -> *mut c_void {
    // SAFETY: the mutex retains the initialized head and list; proc_node is the first field.
    unsafe { (*head.cast::<hlist_head>()).first.cast() }
}

/// # Safety
/// The matching global mutex must retain this listed process and its links.
pub(super) unsafe fn bg_proc_next(proc: *mut c_void) -> *mut c_void {
    // SAFETY: proc_node is a live initialized list node under the caller's mutex.
    unsafe { (*proc.cast::<binder_proc>()).proc_node.next.cast() }
}

/// # Safety
/// The process must remain live under its native pin or global mutex.
pub(super) unsafe fn bg_proc_task(proc: *mut c_void) -> *mut c_void {
    // SAFETY: a live binder_proc owns its tsk reference from open until binder_free_proc.
    unsafe {
        addr_of!((*proc.cast::<binder_proc>()).tsk)
            .read_volatile()
            .cast()
    }
}

/// # Safety
/// The process must remain live.
pub(super) unsafe fn bg_proc_pid(proc: *mut c_void) -> i32 {
    // SAFETY: the retained process has an initialized, immutable PID.
    unsafe { addr_of!((*proc.cast::<binder_proc>()).pid).read_volatile() }
}

pub(super) struct InnerLock(*mut raw_spinlock_t);

impl Drop for InnerLock {
    fn drop(&mut self) {
        // SAFETY: the callers retain this allocation and release the acquired lock on this task.
        unsafe { _raw_spin_unlock(self.0) };
    }
}

/// # Safety
/// Process retained by the caller; its inner_lock must not already be held by this task.
pub(super) unsafe fn bg_proc_lock(proc: *mut c_void) -> InnerLock {
    // SAFETY: this live process retains the initialized lock for the guard's use.
    unsafe {
        let lock = addr_of_mut!((*proc.cast::<binder_proc>()).inner_lock).cast();
        _raw_spin_lock(lock);
        InnerLock(lock)
    }
}

/// # Safety
/// The caller retains the live process and holds inner_lock for the list walk.
pub(super) unsafe fn bg_proc_todo(proc: *mut c_void) -> *mut c_void {
    // SAFETY: taking the address of the embedded list does not read or borrow its links.
    unsafe { addr_of_mut!((*proc.cast::<binder_proc>()).todo).cast() }
}

/// # Safety
/// The caller holds this live process's inner_lock.
pub(super) unsafe fn bg_proc_frozen(proc: *mut c_void) -> u8 {
    // SAFETY: the locked byte is sampled without creating a Rust bool (stock tests == 1).
    unsafe {
        addr_of!((*proc.cast::<binder_proc>()).is_frozen)
            .cast::<u8>()
            .read_volatile()
    }
}

/// # Safety
/// The caller holds this live process's inner_lock.
pub(super) unsafe fn bg_proc_thaw(proc: *mut c_void) {
    // SAFETY: inner_lock serializes the byte update against native freeze/reset.
    unsafe {
        addr_of_mut!((*proc.cast::<binder_proc>()).is_frozen)
            .cast::<u8>()
            .write_volatile(0)
    };
}

/// # Safety
/// The caller holds inner_lock on the live process containing the tree.
pub(super) unsafe fn bg_thread_first(proc: *mut c_void) -> *mut c_void {
    // SAFETY: the lock retains the root and its members; each node is embedded in a thread.
    unsafe {
        let node = rb_first(addr_of!((*proc.cast::<binder_proc>()).threads));
        if node.is_null() {
            ptr::null_mut()
        } else {
            node.cast::<u8>()
                .sub(offset_of!(binder_thread, rb_node))
                .cast()
        }
    }
}

/// # Safety
/// The caller holds inner_lock on the thread's live owner process.
pub(super) unsafe fn bg_thread_next(thread: *mut c_void) -> *mut c_void {
    // SAFETY: inner_lock serializes rb_erase and retains the embedded node and successor.
    unsafe {
        let node = rb_next(addr_of!((*thread.cast::<binder_thread>()).rb_node));
        if node.is_null() {
            ptr::null_mut()
        } else {
            node.cast::<u8>()
                .sub(offset_of!(binder_thread, rb_node))
                .cast()
        }
    }
}

/// # Safety
/// The live thread must remain retained by Binder.
pub(super) unsafe fn bg_thread_task(thread: *mut c_void) -> *mut c_void {
    // SAFETY: Binder installs and retains this task until binder_free_thread.
    unsafe {
        addr_of!((*thread.cast::<binder_thread>()).task)
            .read_volatile()
            .cast()
    }
}

/// # Safety
/// The live thread must remain retained by Binder.
pub(super) unsafe fn bg_thread_pid(thread: *mut c_void) -> i32 {
    // SAFETY: the retained thread has an initialized, immutable PID.
    unsafe { addr_of!((*thread.cast::<binder_thread>()).pid).read_volatile() }
}

/// # Safety
/// The caller holds proc.inner_lock on this live thread.
pub(super) unsafe fn bg_thread_dead(thread: *mut c_void) -> bool {
    // SAFETY: the owning inner_lock protects the sampled byte; no native bool is constructed.
    unsafe {
        addr_of!((*thread.cast::<binder_thread>()).is_dead)
            .cast::<u8>()
            .read_volatile()
            & 1
            != 0
    }
}

/// # Safety
/// The caller holds proc.inner_lock throughout the list walk.
pub(super) unsafe fn bg_thread_todo(thread: *mut c_void) -> *mut c_void {
    // SAFETY: the caller retains the thread and the embedded todo head.
    unsafe { addr_of_mut!((*thread.cast::<binder_thread>()).todo).cast() }
}

/// # Safety
/// The caller holds proc.inner_lock until it finishes using the stack transaction.
pub(super) unsafe fn bg_thread_stack(thread: *mut c_void) -> *mut c_void {
    // SAFETY: the caller's inner_lock protects the thread stack until the matching unlock.
    unsafe {
        addr_of!((*thread.cast::<binder_thread>()).transaction_stack)
            .read_volatile()
            .cast()
    }
}

/// # Safety
/// The owning inner_lock protects this live Binder work list.
pub(super) unsafe fn bg_work_first(head: *mut c_void) -> *mut c_void {
    // SAFETY: each non-head link is the first field of a live binder_work.
    let node = unsafe { (*head.cast::<list_head>()).next.cast() };
    if node == head {
        ptr::null_mut()
    } else {
        node
    }
}

/// # Safety
/// The owning inner_lock retains this work list and its current member.
pub(super) unsafe fn bg_work_next(head: *mut c_void, work: *mut c_void) -> *mut c_void {
    // SAFETY: the locked list links are stable, and work.entry is its first field.
    let node = unsafe { (*work.cast::<binder_work>()).entry.next.cast() };
    if node == head {
        ptr::null_mut()
    } else {
        node
    }
}

/// # Safety
/// The caller retains the live work entry.
pub(super) unsafe fn bg_work_type(work: *mut c_void) -> i32 {
    // SAFETY: the retained entry has initialized immutable type metadata.
    unsafe { (*work.cast::<binder_work>()).type_ as i32 }
}

/// # Safety
/// The caller must verify BINDER_WORK_TRANSACTION and retain the work entry.
pub(super) unsafe fn bg_work_transaction(work: *mut c_void) -> *mut c_void {
    // SAFETY: that type is embedded at this offset in the live containing transaction.
    unsafe {
        work.cast::<u8>()
            .sub(offset_of!(binder_transaction, work))
            .cast()
    }
}

/// # Safety
/// The transaction must remain live under its owning inner_lock until guard drop.
pub(super) unsafe fn bg_trans_lock(trans: *mut c_void) -> InnerLock {
    // SAFETY: the caller pins the storage and follows Binder's inner_lock-to-transaction order.
    unsafe {
        let lock = addr_of_mut!((*trans.cast::<binder_transaction>()).lock).cast();
        _raw_spin_lock(lock);
        InnerLock(lock)
    }
}

/// # Safety
/// The caller must hold this live transaction's lock.
pub(super) unsafe fn bg_trans_thread(trans: *mut c_void) -> *mut c_void {
    // SAFETY: Binder's transaction lock serializes pointer clearing in teardown.
    unsafe { (*trans.cast::<binder_transaction>()).to_thread.cast() }
}

/// # Safety
/// The caller must hold this live transaction's lock while using the target.
pub(super) unsafe fn bg_trans_proc(trans: *mut c_void) -> *mut c_void {
    // SAFETY: Binder clears to_proc under this lock before dropping the native target.
    unsafe { (*trans.cast::<binder_transaction>()).to_proc.cast() }
}

/// # Safety
/// The caller must hold this live transaction's lock.
pub(super) unsafe fn bg_trans_need_reply(trans: *mut c_void) -> bool {
    // SAFETY: copy only bindgen's bitfield storage under the lock, not a reference to the transaction.
    unsafe {
        addr_of!((*trans.cast::<binder_transaction>())._bitfield_1)
            .read()
            .get(0, 1)
            != 0
    }
}

/// # Safety
/// The caller retains the live transaction.
pub(super) unsafe fn bg_trans_flags(trans: *mut c_void) -> u32 {
    // SAFETY: flags were initialized before the transaction was published.
    unsafe { (*trans.cast::<binder_transaction>()).flags }
}

/// # Safety
/// The caller retains the live transaction.
pub(super) unsafe fn bg_trans_code(trans: *mut c_void) -> i32 {
    // SAFETY: code was initialized before the transaction was published.
    unsafe { (*trans.cast::<binder_transaction>()).code as i32 }
}

pub(super) struct Request<'a>(&'a binder_transaction_data);

impl<'a> Request<'a> {
    /// # Safety
    /// The initialized request must remain live and unmodified for the borrow.
    pub(super) unsafe fn borrow(request: *mut c_void) -> Self {
        // SAFETY: the Binder caller retains its initialized stack snapshot for this borrow.
        Self(unsafe { &*request.cast() })
    }

    pub(super) fn oneway(&self) -> bool {
        self.0.flags & 1 != 0
    }

    pub(super) fn code(&self) -> i32 {
        self.0.code as i32
    }

    pub(super) fn size(&self) -> usize {
        self.0.data_size as usize
    }

    pub(super) fn user_buffer(&self) -> usize {
        // SAFETY: Binder copied the union bits into its stack; ptr.buffer is a plain integer.
        unsafe { self.0.data.ptr.buffer as usize }
    }
}

/// # Safety
/// The allocator wrapper mutex holds a live free_async_space field in binder_proc.alloc.
pub(super) unsafe fn bg_alloc_owner(space: *mut usize) -> (*mut c_void, i32) {
    // SAFETY: recover the owning allocation from its proven member, not an arbitrary address.
    unsafe {
        let alloc = space
            .cast::<u8>()
            .sub(offset_of!(binder_alloc, free_async_space));
        let proc = alloc
            .sub(offset_of!(binder_proc, alloc))
            .cast::<binder_proc>();
        (
            bg_proc_task(proc.cast()),
            (*alloc.cast::<binder_alloc>()).pid,
        )
    }
}

// SPDX-License-Identifier: GPL-2.0

//! The objects of the Binder driver (`drivers/android/binder_internal.h`), with their locks.
//!
//! Binder's structures are private to the driver and differ between branches. This module reads
//! them through the layout of the branch being built and keeps the differences inside: one source
//! builds on 6.12 and 6.18.
//!
//! An object is only ever borrowed. A vendor hook, a locked walk or a lock guard proves that it
//! stays allocated for the borrow. The fields that Binder protects with a lock are reachable only
//! through a guard of that lock:
//!
//! | Lock | Proof | Protects |
//! |---|---|---|
//! | `proc->inner_lock` | [`ProcGuard`], [`ProcLocked`] | the thread tree, the todo lists, `is_frozen`, and each thread's stack, todo list and `is_dead` |
//! | `t->lock` | [`TransactionGuard`] | `from`, `to_proc`, `to_thread` |
//! | `binder_procs_lock` | [`ProcListGuard`] | the list of all processes |
//!
//! The lock order is binder.c's: `binder_procs_lock`, then a process's `inner_lock`, then a
//! transaction's `lock`. The types do not enforce it: never lock a process while a transaction
//! lock is held, and never lock the process that a hook already holds locked. Lockdep reports
//! both.
//!
//! A transaction is lent in the state it is in, and each state allows what is safe there:
//!
//! | View | State | Adds |
//! |---|---|---|
//! | [`Fresh`] | just allocated, nothing set but the vendor word | only the vendor word |
//! | [`Transaction`] | any later state | flags, code, the vendor word, the lock |
//! | [`Pending`] | not yet delivered to user space | [`Pending::buffer`] |
//! | [`Outgoing`] | being queued by the running task | [`Outgoing::parent`] |
//!
//! Fields that Binder sets before it publishes an object are plain reads; fields that change are
//! read once with `READ_ONCE`, as in C.
//!
//! ```ignore
//! use lunar::binder::{Proc, Thread};
//!
//! // C: spin_lock(&proc->inner_lock);
//! //    t = thread->transaction_stack;
//! //    sync = t && !(t->flags & TF_ONE_WAY);
//! //    spin_unlock(&proc->inner_lock);
//! fn waits_for_reply(proc: &Proc, thread: &Thread) -> bool {
//!     let inner = proc.lock();
//!     inner
//!         .thread(thread)
//!         .and_then(|thread| thread.stack())
//!         .is_some_and(|t| !t.oneway())
//! }
//! ```
//!
//! The layouts are not part of the KMI. Fields are reached by name through the bindgen layout of
//! the branch being built, so a tag that moves a field moves the read with it, and one that
//! renames or drops a field stops the build. Bitfields are decoded with bindgen's getters, which
//! follow a bit within its storage unit; a bit that moves to another unit reads as 0 unnoticed.

use crate::{
    bindings,
    c_owned::{
        SpinGuard,
        SpinLock, //
    },
    task::Task, //
};
use core::{
    marker::PhantomData,
    mem::{
        offset_of,
        MaybeUninit, //
    },
    ops::Deref,
    ptr::{
        self,
        addr_of,
        addr_of_mut,
        NonNull, //
    }, //
};
use kernel::types::Opaque;

/// `TF_ONE_WAY` (uapi `enum transaction_flags`) in `binder_transaction.flags` and
/// `binder_transaction_data.flags`.
const ONE_WAY: u32 = 0x01;

/// `BINDER_WORK_TRANSACTION` (`enum binder_work_type`, explicitly 1 on both branches).
const WORK_TRANSACTION: u32 = 1;

/// Borrows the object at `ptr` as `T`, or `None` for NULL.
///
/// # Safety
/// A non-null `ptr` points to an object that stays allocated for `'a`, and `T` is a transparent
/// wrapper of `Opaque` of its type.
#[inline(always)]
unsafe fn borrow<'a, T, U>(ptr: *mut U) -> Option<&'a T> {
    // SAFETY: the caller guarantees liveness for 'a; Opaque admits any bytes and concurrent
    // writers, so the shared borrow asserts nothing about the fields.
    NonNull::new(ptr).map(|ptr| unsafe { &*ptr.as_ptr().cast::<T>() })
}

/// A zeroed value of the type that `_ptr` points to. See [`bits`].
#[inline(always)]
pub(crate) fn zeroed<T>(_ptr: *mut T) -> MaybeUninit<T> {
    MaybeUninit::zeroed()
}

/// A copy of the C object at `$ptr` with only the bitfield storage `$unit` filled in, for
/// bindgen's getters: the bit positions inside the unit come from the header, not from this
/// crate. The unit itself is named here, so the field must stay in it.
///
/// The unit is read with `read_volatile`, as a C bitfield read reads its unit; the unit's
/// alignment is 1, so the compiler may split the access into bytes. Expand it inside
/// `unsafe`: `$ptr` points to a live object, and all-zero bytes are a valid value of its type
/// (true of Binder's structures: integers, raw pointers and `bool`s).
macro_rules! bits {
    ($ptr:expr, $unit:ident) => {{
        let ptr = $ptr;
        let mut copy = $crate::binder::zeroed(ptr);
        ::core::ptr::addr_of_mut!((*copy.as_mut_ptr()).$unit)
            .write(::core::ptr::addr_of!((*ptr).$unit).read_volatile());
        copy.assume_init()
    }};
}

pub(crate) use bits;

macro_rules! view {
    ($(#[$doc:meta])* $name:ident, $raw:ident) => {
        $(#[$doc])*
        #[repr(transparent)]
        pub struct $name(Opaque<bindings::$raw>);

        impl $name {
            /// Borrows the C object at `ptr`.
            ///
            /// # Safety
            /// `ptr` points to a live object that stays allocated for `'a`.
            #[doc(hidden)]
            #[inline(always)]
            pub unsafe fn from_raw<'a>(ptr: *mut bindings::$raw) -> &'a Self {
                // SAFETY: the caller guarantees a live object for 'a; Self is a transparent
                // wrapper of Opaque.
                unsafe { &*ptr.cast::<Self>() }
            }

            /// The address of the C object, for C code. It stays valid for the borrow.
            #[inline(always)]
            pub fn as_ptr(&self) -> *mut bindings::$raw {
                self.0.get()
            }
        }

        /// The same object: compares addresses.
        impl PartialEq for $name {
            #[inline(always)]
            fn eq(&self, other: &Self) -> bool {
                ptr::eq(self, other)
            }
        }

        impl Eq for $name {}
    };
}

view!(
    /// A Binder process (`struct binder_proc`): one open of a Binder device.
    Proc,
    binder_proc
);

view!(
    /// A thread of a Binder process (`struct binder_thread`).
    Thread,
    binder_thread
);

view!(
    /// A transaction or a reply (`struct binder_transaction`).
    ///
    /// Its buffer is not reachable from here: user space frees it once the transaction is
    /// delivered, under a lock that the holder of this view may not hold. See [`Pending`].
    ///
    /// Only the transaction's target side pops it from the sender's stack and drops the sender
    /// (a reply, the target thread's exit, a failed reply). Every lender of this view is that
    /// side, holds the inner lock that side takes first, or lends a transaction that the target
    /// has not received yet; a new lender must keep that rule.
    Transaction,
    binder_transaction
);

view!(
    /// The buffer that holds a transaction's data (`struct binder_buffer`).
    Buffer,
    binder_buffer
);

view!(
    /// A Binder object owned by a process (`struct binder_node`).
    Node,
    binder_node
);

view!(
    /// An item of a todo list (`struct binder_work`).
    Work,
    binder_work
);

view!(
    /// The transaction a process sends, as it passed it in (`struct binder_transaction_data`).
    TransactionData,
    binder_transaction_data
);

view!(
    /// The buffer allocator of a process (`struct binder_alloc`).
    Alloc,
    binder_alloc
);

/// A scheduling policy and priority (`struct binder_priority`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Priority {
    /// `SCHED_NORMAL`, `SCHED_FIFO`, ...
    pub policy: u32,
    /// The kernel priority: 0 to 99 is realtime, 100 to 139 is nice -20 to 19.
    pub prio: i32,
}

impl Proc {
    /// The process ID (`proc->pid`), fixed at open.
    #[inline]
    pub fn pid(&self) -> i32 {
        // SAFETY: the borrow keeps the process allocated; pid does not change after open.
        unsafe { (*self.as_ptr()).pid }
    }

    /// The task that opened the device (`proc->tsk`).
    ///
    /// The process holds a reference to it until it is freed.
    #[inline]
    pub fn task(&self) -> Option<&Task> {
        // SAFETY: the borrow keeps the process allocated, and the process holds its task
        // reference until binder_free_proc().
        unsafe { borrow(addr_of!((*self.as_ptr()).tsk).read_volatile()) }
    }

    /// Takes the process's inner lock (C `binder_inner_proc_lock()`); dropping the guard
    /// releases it.
    ///
    /// Not while a transaction lock is held, and not on a process that the running hook already
    /// holds locked.
    #[inline]
    pub fn lock(&self) -> ProcGuard<'_> {
        // SAFETY: the borrow keeps the process and its initialized lock in place.
        let lock = unsafe { SpinLock::from_raw(addr_of_mut!((*self.as_ptr()).inner_lock)) };
        ProcGuard {
            proc: self,
            _guard: lock.lock(),
        }
    }

    /// Sets the priority that the process's threads take when they start a transaction
    /// (`proc->default_priority`), with one volatile store, as C's `WRITE_ONCE()`.
    #[inline]
    pub fn set_default_priority(&self, priority: Priority) {
        let value = bindings::binder_priority {
            sched_policy: priority.policy,
            prio: priority.prio,
        };
        // SAFETY: the borrow keeps the process allocated. Binder copies the field without a
        // lock, so a volatile store is what C's WRITE_ONCE() does; neither promises one access.
        unsafe { addr_of_mut!((*self.as_ptr()).default_priority).write_volatile(value) };
    }
}

impl Thread {
    /// The thread ID (`thread->pid`), fixed at creation.
    #[inline]
    pub fn pid(&self) -> i32 {
        // SAFETY: the borrow keeps the thread allocated; pid does not change after creation.
        unsafe { (*self.as_ptr()).pid }
    }

    /// The thread's task (`thread->task`).
    #[inline]
    pub fn task(&self) -> &Task {
        // SAFETY: the borrow keeps the thread allocated; Binder sets the task with a reference
        // when it creates the thread and drops it only in binder_free_thread().
        unsafe { Task::from_raw(addr_of!((*self.as_ptr()).task).read_volatile()) }
    }

    /// The process of the thread (`thread->proc`).
    #[inline]
    pub fn proc(&self) -> &Proc {
        // SAFETY: proc is fixed at creation. Binder frees a process only once its thread tree is
        // empty (binder_proc_dec_tmpref()), and a thread that leaves the tree first takes a
        // temporary reference to the process (binder_thread_release()), dropped when the thread
        // is freed; so the process outlives the borrowed thread.
        unsafe { Proc::from_raw((*self.as_ptr()).proc_) }
    }
}

impl Transaction {
    /// The transaction flags (`t->flags`, `TF_*`).
    #[inline]
    pub fn flags(&self) -> u32 {
        // SAFETY: the borrow keeps the transaction allocated; flags are set before Binder
        // queues it, and every view but Fresh comes later.
        unsafe { (*self.as_ptr()).flags }
    }

    /// Whether the transaction is one-way (`TF_ONE_WAY`).
    #[inline]
    pub fn oneway(&self) -> bool {
        self.flags() & ONE_WAY != 0
    }

    /// The transaction code (`t->code`).
    #[inline]
    pub fn code(&self) -> u32 {
        // SAFETY: as for flags.
        unsafe { (*self.as_ptr()).code }
    }

    /// The thread ID of the sender (`t->from_tid`), fixed at creation.
    #[inline]
    pub fn from_tid(&self) -> i32 {
        // SAFETY: as for flags.
        unsafe { (*self.as_ptr()).from_tid }
    }

    /// Whether this is a synchronous transaction that waits for a reply.
    ///
    /// 6.12 reads `t->need_reply`; 6.18 dropped that field, and this is
    /// `!t->is_async && !t->is_reply`. Both are set before Binder queues the transaction, so the
    /// two branches agree in every hook that lends this view.
    #[inline]
    pub fn need_reply(&self) -> bool {
        // SAFETY: the borrow keeps the transaction allocated.
        unsafe { crate::binder_abi::need_reply(self.as_ptr()) }
    }

    /// The vendor word (`t->android_vendor_data1`), as one `READ_ONCE`.
    #[inline]
    pub fn vendor_data(&self) -> u64 {
        // SAFETY: the borrow keeps the transaction allocated; READ_ONCE of a u64.
        unsafe { addr_of!((*self.as_ptr()).android_vendor_data1).read_volatile() }
    }

    /// Sets the vendor word (`t->android_vendor_data1`), as one `WRITE_ONCE`.
    #[inline]
    pub fn set_vendor_data(&self, value: u64) {
        // SAFETY: the borrow keeps the transaction allocated; WRITE_ONCE of a u64.
        unsafe { addr_of_mut!((*self.as_ptr()).android_vendor_data1).write_volatile(value) };
    }

    /// Takes the transaction's lock (`spin_lock(&t->lock)`); dropping the guard releases it.
    ///
    /// Take it after any process inner lock, never before.
    #[inline]
    pub fn lock(&self) -> TransactionGuard<'_> {
        // SAFETY: the borrow keeps the transaction and its initialized lock in place.
        let lock = unsafe { SpinLock::from_raw(addr_of_mut!((*self.as_ptr()).lock)) };
        TransactionGuard {
            transaction: self,
            _guard: lock.lock(),
        }
    }
}

/// A transaction that Binder has just allocated (`android_vh_binder_transaction_init`).
///
/// 6.18 calls that hook before it sets the flags and the code, so only the vendor word is
/// reachable here.
#[repr(transparent)]
pub struct Fresh(Transaction);

impl Fresh {
    /// Borrows a transaction that the running task has just allocated.
    ///
    /// # Safety
    /// `ptr` points to a live transaction, and stays allocated for `'a`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::binder_transaction) -> &'a Self {
        // SAFETY: the caller guarantees a live transaction for 'a; Fresh is transparent.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The vendor word (`t->android_vendor_data1`), as one `READ_ONCE`.
    #[inline]
    pub fn vendor_data(&self) -> u64 {
        self.0.vendor_data()
    }

    /// Sets the vendor word (`t->android_vendor_data1`), as one `WRITE_ONCE`.
    #[inline]
    pub fn set_vendor_data(&self, value: u64) {
        self.0.set_vendor_data(value)
    }

    /// The address of the C object, for C code. It stays valid for the borrow.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::binder_transaction {
        self.0.as_ptr()
    }
}

/// A transaction that Binder has not yet delivered to user space.
///
/// Its buffer stays allocated: user space frees a buffer (`BC_FREE_BUFFER`) only after delivery,
/// and every other path first takes the transaction off its todo list. The
/// `android_vh_binder_set_priority` hook, [`Work::transaction`] and [`Outgoing`] lend one.
#[repr(transparent)]
pub struct Pending(Transaction);

impl Pending {
    /// Borrows a transaction that Binder has not yet delivered.
    ///
    /// # Safety
    /// `ptr` points to a live transaction that stays allocated and undelivered for `'a`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::binder_transaction) -> &'a Self {
        // SAFETY: the caller guarantees a live, undelivered transaction for 'a; Pending is
        // transparent.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The buffer of the transaction (`t->buffer`).
    #[inline]
    pub fn buffer(&self) -> Option<&Buffer> {
        // SAFETY: the borrow keeps the transaction allocated and undelivered, so the buffer
        // stays attached and allocated; READ_ONCE of the pointer.
        unsafe { borrow(addr_of!((*self.as_ptr()).buffer).read_volatile()) }
    }
}

impl Deref for Pending {
    type Target = Transaction;

    #[inline(always)]
    fn deref(&self) -> &Transaction {
        &self.0
    }
}

/// A transaction that the running task is sending, as `binder_proc_transaction()` queues it.
///
/// Only the `android_vh_binder_proc_transaction` and `android_vh_binder_proc_transaction_finish`
/// hooks lend one: binder.c calls both from the sender's `binder_transaction()`, with the
/// target's inner lock held.
#[repr(transparent)]
pub struct Outgoing(Pending);

impl Outgoing {
    /// Borrows a transaction that the running task is sending.
    ///
    /// # Safety
    /// `ptr` points to a live transaction that the running task is queueing with
    /// `binder_proc_transaction()`, and stays inside that call for `'a`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::binder_transaction) -> &'a Self {
        // SAFETY: the caller guarantees a live transaction for 'a; Outgoing is transparent.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The transaction that the sender is serving (`t->from_parent`); `None` for a one-way
    /// transaction or one sent outside any transaction.
    ///
    /// The parent is the top of the sender's stack, and its target thread is the sender. Only
    /// the sender's reply or exit frees it, and the sender is running this call. It has been
    /// delivered, so its buffer is not reachable.
    #[inline]
    pub fn parent(&self) -> Option<&Transaction> {
        // SAFETY: from_parent was set by this task before it queued the transaction, and the
        // parent stays allocated while this task runs (above).
        unsafe { borrow(addr_of!((*self.as_ptr()).from_parent).read_volatile()) }
    }
}

impl Deref for Outgoing {
    type Target = Pending;

    #[inline(always)]
    fn deref(&self) -> &Pending {
        &self.0
    }
}

impl Buffer {
    /// Whether the buffer holds a one-way transaction (`buffer->async_transaction`).
    #[inline]
    pub fn async_transaction(&self) -> bool {
        // SAFETY: the borrow keeps the buffer allocated, and zero is a valid binder_buffer.
        // Other bits of the storage unit change under the allocator's lock; C reads the unit
        // the same way.
        let copy = unsafe { bits!(self.as_ptr(), _bitfield_1) };
        copy.async_transaction() != 0
    }

    /// The node the transaction goes to (`buffer->target_node`); `None` for a reply.
    #[inline]
    pub fn target_node(&self) -> Option<&Node> {
        // SAFETY: the borrow keeps the buffer allocated; the buffer holds a reference to its
        // target node until Binder releases the buffer.
        unsafe { borrow(addr_of!((*self.as_ptr()).target_node).read_volatile()) }
    }
}

impl Node {
    /// The scheduling policy that transactions to the node run with (`node->sched_policy`),
    /// fixed when the node is created.
    #[inline]
    pub fn sched_policy(&self) -> u32 {
        self.fixed().sched_policy().into()
    }

    /// The minimum priority of transactions to the node (`node->min_priority`), fixed when the
    /// node is created.
    #[inline]
    pub fn min_priority(&self) -> i32 {
        self.fixed().min_priority.into()
    }

    /// The anonymous struct of `sched_policy`, `inherit_rt`, `accept_fds`, `txn_security_ctx`
    /// and `min_priority`, all set before Binder publishes the node.
    #[inline(always)]
    fn fixed(&self) -> bindings::binder_node__bindgen_ty_3 {
        // SAFETY: the borrow keeps the node allocated; one volatile read of a small struct that
        // does not change after creation.
        unsafe { addr_of!((*self.as_ptr()).__bindgen_anon_3).read_volatile() }
    }
}

impl Work {
    /// The transaction, if this item is one (`BINDER_WORK_TRANSACTION`).
    ///
    /// A queued transaction has not been delivered yet.
    #[inline]
    pub fn transaction(&self) -> Option<&Pending> {
        let work = self.as_ptr();
        // SAFETY: the borrow keeps the item allocated; its type is fixed while it is queued.
        let kind = unsafe { (*work).type_ } as u32;
        if kind != WORK_TRANSACTION {
            return None;
        }
        // SAFETY: an item of this type is the `work` member of a transaction. The lock that lent
        // the item keeps it queued for the borrow, so the transaction stays allocated and
        // undelivered.
        unsafe {
            borrow(
                work.cast::<u8>()
                    .sub(offset_of!(bindings::binder_transaction, work))
                    .cast::<bindings::binder_transaction>(),
            )
        }
    }
}

impl TransactionData {
    /// Whether the transaction is one-way (`TF_ONE_WAY`).
    #[inline]
    pub fn oneway(&self) -> bool {
        // SAFETY: the borrow keeps the caller's copy allocated and initialized.
        unsafe { (*self.as_ptr()).flags & ONE_WAY != 0 }
    }

    /// The transaction code.
    #[inline]
    pub fn code(&self) -> u32 {
        // SAFETY: as for oneway.
        unsafe { (*self.as_ptr()).code }
    }

    /// The size of the data in bytes.
    #[inline]
    pub fn size(&self) -> usize {
        // SAFETY: as for oneway.
        unsafe { (*self.as_ptr()).data_size as usize }
    }

    /// The user-space address of the data.
    #[inline]
    pub fn buffer(&self) -> usize {
        // SAFETY: as for oneway; the union member is a plain integer in either reading.
        unsafe { (*self.as_ptr()).data.ptr.buffer as usize }
    }
}

impl Alloc {
    /// The allocator whose `free_async_space` is at `space`, as the
    /// `android_vh_binder_alloc_new_buf_locked` hook passes it.
    ///
    /// # Safety
    /// `space` is `&alloc->free_async_space` of a live allocator that stays allocated for `'a`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_free_async_space<'a>(space: *mut usize) -> &'a Self {
        // SAFETY: the caller guarantees the member of a live allocator.
        unsafe {
            Self::from_raw(
                space
                    .cast::<u8>()
                    .sub(offset_of!(bindings::binder_alloc, free_async_space))
                    .cast(),
            )
        }
    }

    /// The space left for one-way transactions (`alloc->free_async_space`), as one `READ_ONCE`.
    ///
    /// The allocator's lock protects it; the `android_vh_binder_alloc_new_buf_locked` hook runs
    /// with that lock held.
    #[inline]
    pub fn free_async_space(&self) -> usize {
        // SAFETY: the borrow keeps the allocator allocated; READ_ONCE of a usize.
        unsafe { addr_of!((*self.as_ptr()).free_async_space).read_volatile() }
    }

    /// The process ID (`alloc->pid`), fixed at open.
    #[inline]
    pub fn pid(&self) -> i32 {
        // SAFETY: the borrow keeps the allocator allocated; binder_alloc_init() sets pid at open.
        unsafe { (*self.as_ptr()).pid }
    }
}

/// A process with its inner lock taken by [`Proc::lock`]; dropping it releases the lock.
#[must_use = "dropping the guard releases the lock at once"]
pub struct ProcGuard<'a> {
    proc: &'a Proc,
    _guard: SpinGuard<'a>,
}

impl Deref for ProcGuard<'_> {
    type Target = ProcLocked;

    #[inline(always)]
    fn deref(&self) -> &ProcLocked {
        // SAFETY: ProcLocked is a transparent wrapper of Proc, and this guard holds the lock.
        unsafe { &*ptr::from_ref(self.proc).cast::<ProcLocked>() }
    }
}

/// A process whose inner lock is held: by a [`ProcGuard`], or by Binder around a hook.
///
/// It has no `lock()`: the lock is already held.
#[repr(transparent)]
pub struct ProcLocked(Proc);

impl ProcLocked {
    /// Borrows a process whose inner lock the caller holds.
    ///
    /// # Safety
    /// `ptr` points to a live process whose inner lock stays held for `'a`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::binder_proc) -> &'a Self {
        // SAFETY: the caller guarantees a live process for 'a; ProcLocked is transparent.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The process ID; see [`Proc::pid`].
    #[inline]
    pub fn pid(&self) -> i32 {
        self.0.pid()
    }

    /// The task that opened the device; see [`Proc::task`].
    #[inline]
    pub fn task(&self) -> Option<&Task> {
        self.0.task()
    }

    /// Sets the default priority; see [`Proc::set_default_priority`].
    #[inline]
    pub fn set_default_priority(&self, priority: Priority) {
        self.0.set_default_priority(priority)
    }

    /// The address of the C object, for C code. It stays valid for the borrow.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::binder_proc {
        self.0.as_ptr()
    }

    /// The threads of the process (`proc->threads`).
    #[inline]
    pub fn threads(&self) -> Threads<'_> {
        // SAFETY: the inner lock keeps the tree and its members in place.
        let first = unsafe { bindings::rb_first(addr_of!((*self.as_ptr()).threads)) };
        Threads {
            node: first,
            _lock: PhantomData,
        }
    }

    /// The process's todo list (`proc->todo`).
    #[inline]
    pub fn todo(&self) -> Works<'_> {
        // SAFETY: the inner lock keeps the list in place.
        unsafe { Works::new(addr_of_mut!((*self.as_ptr()).todo)) }
    }

    /// Whether the process is frozen (`proc->is_frozen`): the byte holds 1, the value the
    /// stock Binder vendor modules compare it with.
    #[inline]
    pub fn frozen(&self) -> bool {
        // SAFETY: the inner lock protects the byte; read it as a byte so that no Rust bool is
        // made from memory that C writes.
        unsafe {
            addr_of!((*self.as_ptr()).is_frozen)
                .cast::<u8>()
                .read_volatile()
                == 1
        }
    }

    /// Clears `proc->is_frozen`, as millet's `reset_isfrozen()` does, so that Binder delivers to
    /// the process again.
    ///
    /// Only the flag: it does not wake threads waiting for the freeze to settle, and does not
    /// touch the process's other freeze state.
    #[inline]
    pub fn thaw(&self) {
        // SAFETY: the inner lock protects the byte; write it as a byte, as for frozen().
        unsafe {
            addr_of_mut!((*self.as_ptr()).is_frozen)
                .cast::<u8>()
                .write_volatile(0)
        }
    }

    /// The thread with the lock that protects it; `None` if it belongs to another process or
    /// has exited.
    ///
    /// An exited thread (`thread->is_dead`, set under this lock) keeps a stack pointer that
    /// Binder no longer maintains, so it is never lent as locked.
    #[inline]
    pub fn thread<'a>(&'a self, thread: &'a Thread) -> Option<&'a ThreadLocked> {
        if thread.proc() != &self.0 {
            return None;
        }
        // SAFETY: the thread belongs to this process, whose inner lock protects is_dead; read it
        // as a byte so that no Rust bool is made from memory that C writes.
        let dead = unsafe {
            addr_of!((*thread.as_ptr()).is_dead)
                .cast::<u8>()
                .read_volatile()
        };
        // SAFETY: ThreadLocked is a transparent wrapper of Thread, and this process's inner
        // lock, held for 'a, protects the live thread's locked fields.
        (dead == 0).then(|| unsafe { &*ptr::from_ref(thread).cast::<ThreadLocked>() })
    }
}

/// A thread whose process's inner lock is held.
///
/// It does not lend its process, which is the locked one.
#[repr(transparent)]
pub struct ThreadLocked(Thread);

impl ThreadLocked {
    /// The thread ID; see [`Thread::pid`].
    #[inline]
    pub fn pid(&self) -> i32 {
        self.0.pid()
    }

    /// The thread's task; see [`Thread::task`].
    #[inline]
    pub fn task(&self) -> &Task {
        self.0.task()
    }

    /// The address of the C object, for C code. It stays valid for the borrow.
    #[inline(always)]
    pub fn as_ptr(&self) -> *mut bindings::binder_thread {
        self.0.as_ptr()
    }

    /// The transaction on top of the thread's stack (`thread->transaction_stack`): the one it is
    /// serving or the one it waits on.
    #[inline]
    pub fn stack(&self) -> Option<&Transaction> {
        // SAFETY: the inner lock protects the stack and keeps the transactions on it allocated.
        unsafe { borrow(addr_of!((*self.as_ptr()).transaction_stack).read_volatile()) }
    }

    /// The thread's todo list (`thread->todo`).
    #[inline]
    pub fn todo(&self) -> Works<'_> {
        // SAFETY: the inner lock keeps the list in place.
        unsafe { Works::new(addr_of_mut!((*self.as_ptr()).todo)) }
    }
}

/// The same thread: compares addresses.
impl PartialEq<Thread> for ThreadLocked {
    #[inline(always)]
    fn eq(&self, other: &Thread) -> bool {
        ptr::eq(&self.0, other)
    }
}

/// The same thread: compares addresses.
impl PartialEq<ThreadLocked> for Thread {
    #[inline(always)]
    fn eq(&self, other: &ThreadLocked) -> bool {
        ptr::eq(self, &other.0)
    }
}

/// The threads of a process, in thread ID order. See [`ProcLocked::threads`].
pub struct Threads<'a> {
    node: *mut bindings::rb_node,
    _lock: PhantomData<&'a ProcLocked>,
}

impl<'a> Iterator for Threads<'a> {
    type Item = &'a ThreadLocked;

    fn next(&mut self) -> Option<&'a ThreadLocked> {
        let node = NonNull::new(self.node)?;
        // SAFETY: the inner lock, held for 'a, serializes rb_erase() and keeps each node and its
        // successor in place; every node is the rb_node member of a thread.
        unsafe {
            self.node = bindings::rb_next(node.as_ptr());
            borrow(
                node.as_ptr()
                    .cast::<u8>()
                    .sub(offset_of!(bindings::binder_thread, rb_node))
                    .cast::<bindings::binder_thread>(),
            )
        }
    }
}

/// The items of a todo list, from the head. See [`ProcLocked::todo`].
pub struct Works<'a> {
    head: *mut bindings::list_head,
    next: *mut bindings::list_head,
    _lock: PhantomData<&'a ProcLocked>,
}

impl Works<'_> {
    /// # Safety
    /// `head` is a todo list that the caller's lock keeps in place for the iterator's lifetime.
    #[inline]
    unsafe fn new(head: *mut bindings::list_head) -> Self {
        Self {
            head,
            // SAFETY: the caller's lock keeps the head and its links in place.
            next: unsafe { (*head).next },
            _lock: PhantomData,
        }
    }
}

impl<'a> Iterator for Works<'a> {
    type Item = &'a Work;

    fn next(&mut self) -> Option<&'a Work> {
        if self.next == self.head {
            return None;
        }
        let entry = self.next;
        // SAFETY: the lock, held for 'a, keeps the links in place; every link but the head is
        // the entry member of a queued item.
        unsafe {
            self.next = (*entry).next;
            borrow(
                entry
                    .cast::<u8>()
                    .sub(offset_of!(bindings::binder_work, entry))
                    .cast::<bindings::binder_work>(),
            )
        }
    }
}

/// A transaction with its lock taken by [`Transaction::lock`]; dropping it releases the lock.
///
/// Do not lock the process or the threads it lends while it is held: Binder takes a transaction
/// lock inside a process's inner lock, never the other way round.
#[must_use = "dropping the guard releases the lock at once"]
pub struct TransactionGuard<'a> {
    transaction: &'a Transaction,
    _guard: SpinGuard<'a>,
}

impl TransactionGuard<'_> {
    /// The sending thread (`t->from`); `None` once it has exited.
    #[inline]
    pub fn from(&self) -> Option<&Thread> {
        // SAFETY: an exiting sender clears the pointer under t->lock before it can be freed
        // (binder_thread_release()). The target side may pop t without t->lock and then drop
        // the sender (binder_send_failed_reply()), but every lender of a Transaction excludes
        // that side (see Transaction), so the sender outlives this guard.
        unsafe { borrow(addr_of!((*self.as_ptr()).from).read_volatile()) }
    }

    /// The target process (`t->to_proc`); `None` once its thread has exited.
    #[inline]
    pub fn to_proc(&self) -> Option<&Proc> {
        // SAFETY: an exiting target thread clears the pointer under t->lock, and
        // binder_free_transaction() reads it under t->lock before it lets the target go; so the
        // target stays allocated while this lock is held.
        unsafe { borrow(addr_of!((*self.as_ptr()).to_proc).read_volatile()) }
    }

    /// The target thread (`t->to_thread`); `None` once it has exited.
    #[inline]
    pub fn to_thread(&self) -> Option<&Thread> {
        // SAFETY: as for to_proc.
        unsafe { borrow(addr_of!((*self.as_ptr()).to_thread).read_volatile()) }
    }
}

impl Deref for TransactionGuard<'_> {
    type Target = Transaction;

    #[inline(always)]
    fn deref(&self) -> &Transaction {
        self.transaction
    }
}

/// The list of all Binder processes and its mutex (binder.c's static `binder_procs` and
/// `binder_procs_lock`).
///
/// The `android_vh_binder_preset` hook passes both; keep the copy and lock it later.
#[derive(Clone, Copy)]
pub struct ProcList {
    head: NonNull<bindings::hlist_head>,
    mutex: NonNull<bindings::mutex>,
}

// SAFETY: the list and its mutex are static in the built-in Binder driver; the copy holds only
// their addresses.
unsafe impl Send for ProcList {}

// SAFETY: as for Send; every access to the list goes through the mutex.
unsafe impl Sync for ProcList {}

impl ProcList {
    /// The list and the mutex that `android_vh_binder_preset` passes; `None` if either is NULL.
    ///
    /// # Safety
    /// Non-null `head` and `mutex` are binder.c's static `binder_procs` and `binder_procs_lock`.
    #[doc(hidden)]
    #[inline(always)]
    pub unsafe fn from_raw(
        head: *mut bindings::hlist_head,
        mutex: *mut bindings::mutex,
    ) -> Option<Self> {
        Some(Self {
            head: NonNull::new(head)?,
            mutex: NonNull::new(mutex)?,
        })
    }

    /// Takes the mutex (`mutex_lock(&binder_procs_lock)`), which may sleep; dropping the guard
    /// releases it.
    ///
    /// Process context only, and before any process or transaction lock: not from a binder hook
    /// that runs under a lock, such as `android_vh_binder_wait_for_work`.
    #[inline]
    pub fn lock(&self) -> ProcListGuard<'_> {
        // SAFETY: the static mutex is initialized and never freed; mutex_lock() checks the
        // context itself (might_sleep()).
        unsafe { bindings::mutex_lock(self.mutex.as_ptr()) };
        ProcListGuard {
            list: self,
            _not_send: PhantomData,
        }
    }
}

/// The process list with its mutex taken by [`ProcList::lock`].
#[must_use = "dropping the guard releases the mutex at once"]
pub struct ProcListGuard<'a> {
    list: &'a ProcList,
    _not_send: PhantomData<*mut ()>,
}

impl ProcListGuard<'_> {
    /// The processes, newest first.
    ///
    /// A listed process stays allocated while the mutex is held: Binder takes it off the list
    /// under the mutex before it frees it (binder_deferred_release()).
    #[inline]
    pub fn iter(&self) -> Procs<'_> {
        Procs {
            // SAFETY: the mutex keeps the head and its links in place.
            node: unsafe { (*self.list.head.as_ptr()).first },
            _lock: PhantomData,
        }
    }
}

impl Drop for ProcListGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: this guard took the mutex on this task, which it cannot leave.
        unsafe { bindings::mutex_unlock(self.list.mutex.as_ptr()) };
    }
}

/// The processes of the list. See [`ProcListGuard::iter`].
pub struct Procs<'a> {
    node: *mut bindings::hlist_node,
    _lock: PhantomData<&'a ProcListGuard<'a>>,
}

impl<'a> Iterator for Procs<'a> {
    type Item = &'a Proc;

    fn next(&mut self) -> Option<&'a Proc> {
        let node = NonNull::new(self.node)?;
        // SAFETY: the mutex, held for 'a, keeps every listed process and its links in place;
        // each node is the proc_node member of a process.
        unsafe {
            self.node = (*node.as_ptr()).next;
            borrow(
                node.as_ptr()
                    .cast::<u8>()
                    .sub(offset_of!(bindings::binder_proc, proc_node))
                    .cast::<bindings::binder_proc>(),
            )
        }
    }
}

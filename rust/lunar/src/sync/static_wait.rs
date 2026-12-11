// SPDX-License-Identifier: GPL-2.0

//! Once-initialized global wait queues.

use crate::bindings;
use core::ffi::CStr;
use core::sync::atomic::{
    AtomicU8,
    Ordering, //
};
use kernel::{
    prelude::*,
    types::Opaque, //
};

/// An address-stable kernel wait queue (`wait_queue_head_t`) in a static. Initialize it before
/// anything can wake or wait on it.
///
/// ```ignore
/// static QUEUE: StaticWaitQueue = StaticWaitQueue::new();
/// static FLAG: AtomicBool = AtomicBool::new(false);
///
/// QUEUE.init(c"my_wait")?; // init_waitqueue_head(&my_wait)
///
/// // Waiter (a freezable kthread):
/// // C: wait_event_freezable(my_wait, READ_ONCE(flag) || kthread_should_stop());
/// QUEUE.wait_freezable(|| FLAG.load(Ordering::Acquire) || ctx.should_stop());
///
/// // Waker:
/// // C: if (waitqueue_active(&my_wait)) { WRITE_ONCE(flag, true); wake_up_interruptible(&my_wait); }
/// if QUEUE.is_active() {
///     FLAG.store(true, Ordering::Release);
///     QUEUE.wake_up();
/// }
/// ```
///
/// Before [`init`](Self::init) has finished, [`is_active`](Self::is_active) is false and
/// [`wake_up`](Self::wake_up) does nothing, so wakers that may run early need no check of their
/// own. Waiting before that panics.
pub struct StaticWaitQueue {
    ready: AtomicU8,
    head: Opaque<bindings::wait_queue_head>,
    key: Opaque<bindings::lock_class_key>,
}

// SAFETY: The kernel wait queue serializes its list under its own spinlock.
unsafe impl Sync for StaticWaitQueue {}

impl StaticWaitQueue {
    /// Declares a global wait queue without allocation.
    pub const fn new() -> Self {
        Self {
            ready: AtomicU8::new(0),
            head: Opaque::uninit(),
            // Lockdep expects uninitialized memory for a statically allocated key (as the
            // kernel crate's `static_lock_class!`); it uses only the key's address.
            key: Opaque::uninit(),
        }
    }

    /// Initializes the queue at its permanent address (C `init_waitqueue_head()`).
    pub fn init(&'static self, name: &'static CStr) -> Result {
        match self
            .ready
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
        {
            Ok(_) => (),
            Err(2) => return Ok(()),
            Err(_) => return Err(EBUSY),
        }
        // SAFETY: This caller exclusively initializes the address-stable queue and its key.
        unsafe {
            bindings::__init_waitqueue_head(self.head.get(), name.as_ptr().cast(), self.key.get())
        };
        self.ready.store(2, Ordering::Release);
        Ok(())
    }

    /// Whether a task waits on the queue: C `waitqueue_active()`, a lockless check.
    ///
    /// As in C, a waiter that is about to enqueue itself may be missed. That is only safe when
    /// the waiter checks its condition after enqueueing (as [`wait_freezable`] does) and the
    /// waker can accept a missed wake, or orders its condition store before this check.
    ///
    /// [`wait_freezable`]: Self::wait_freezable
    pub fn is_active(&'static self) -> bool {
        if self.ready.load(Ordering::Acquire) != 2 {
            return false;
        }
        let head = self.head.get();
        // SAFETY: The queue is initialized. `list_empty()` is `READ_ONCE(head->next) == head`;
        // the list stays allocated as the queue is static.
        unsafe {
            let list = core::ptr::addr_of_mut!((*head).head);
            core::ptr::read_volatile(core::ptr::addr_of!((*list).next)) != list
        }
    }

    /// Wakes the interruptible waiters (C `wake_up_interruptible()`). Publish the condition
    /// before calling this. Does nothing before [`init`](Self::init).
    pub fn wake_up(&'static self) {
        if self.ready.load(Ordering::Acquire) != 2 {
            return;
        }
        // SAFETY: The queue is initialized. A null key is valid for ordinary wait entries.
        unsafe {
            bindings::__wake_up(
                self.head.get(),
                bindings::TASK_INTERRUPTIBLE,
                1,
                core::ptr::null_mut(),
            )
        };
    }

    /// Sleeps until `cond()` is true: C `wait_event_freezable()`.
    ///
    /// The sleep is interruptible and freezable (`TASK_INTERRUPTIBLE | TASK_FREEZABLE`): the
    /// freezer can freeze the task while it sleeps here. The task enqueues itself before each
    /// check of `cond()`, so a wake between a check and the sleep is not lost. `cond()` runs with
    /// the task state set, so it must not sleep. Returns 0 once `cond()` holds, or the error that
    /// a pending signal gives (`-ERESTARTSYS`). A kernel thread gets that error once it is asked
    /// to stop (C `kthread_stop()` sets `TIF_NOTIFY_SIGNAL`), and on every later call, so put
    /// the stop check in `cond()`, as in the example. Panics before [`init`](Self::init).
    pub fn wait_freezable(&'static self, mut cond: impl FnMut() -> bool) -> i32 {
        assert_eq!(self.ready.load(Ordering::Acquire), 2);
        if cond() {
            return 0;
        }
        let head = self.head.get();
        let entry = Opaque::<bindings::wait_queue_entry>::uninit();
        // SAFETY: The entry's stack address stays fixed for the entire time it can be queued.
        unsafe { bindings::init_wait_entry(entry.get(), 0) };
        let ret = loop {
            // SAFETY: The queue and entry are live. This queues the current task and sets its
            // state before `cond()` is read.
            let interrupted = unsafe {
                bindings::prepare_to_wait_event(
                    head,
                    entry.get(),
                    (bindings::TASK_INTERRUPTIBLE | bindings::TASK_FREEZABLE) as _,
                )
            };
            if cond() {
                break 0;
            }
            if interrupted != 0 {
                // C returns here without `finish_wait()`: `prepare_to_wait_event()` already
                // dequeued the entry and left the task state alone.
                return interrupted as i32;
            }
            // SAFETY: `prepare_to_wait_event()` set the task state and linked the stack entry.
            unsafe { bindings::schedule() };
        };
        // SAFETY: Removes the entry if still linked and sets the task running.
        unsafe { bindings::finish_wait(head, entry.get()) };
        ret
    }
}

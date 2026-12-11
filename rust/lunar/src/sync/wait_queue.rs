// SPDX-License-Identifier: GPL-2.0

//! Predicate-based interruptible waits on a Linux wait queue.

use crate::{
    bindings,
    prelude::*, //
};
use kernel::{
    error::Error,
    sync::LockClassKey,
    types::Opaque, //
};

/// A pinned wait queue for nonexclusive interruptible waiters.
#[pin_data]
pub struct WaitQueue {
    #[pin]
    head: Opaque<bindings::wait_queue_head>,
}

// SAFETY: the queue has no task-local ownership and its address is pinned after initialization.
unsafe impl Send for WaitQueue {}

// SAFETY: the native wait queue serializes list operations and task state changes.
unsafe impl Sync for WaitQueue {}

impl WaitQueue {
    /// Initializes a queue with a lockdep name and a permanent class key.
    pub fn new(name: &'static CStr, key: Pin<&'static LockClassKey>) -> impl PinInit<Self> {
        pin_init!(Self {
            head <- Opaque::ffi_init(move |head| {
                // SAFETY: head is pinned writable storage and both lockdep arguments are static.
                unsafe { bindings::__init_waitqueue_head(head, name.as_ptr().cast(), key.as_ptr()) };
            }),
        })
    }

    /// Wakes interruptible waiters. Publish the condition before calling this.
    pub fn wake_up(&self) {
        // SAFETY: the head is live. A null key is valid for ordinary wait entries.
        unsafe {
            bindings::__wake_up(
                self.head.get(),
                bindings::TASK_INTERRUPTIBLE,
                1,
                core::ptr::null_mut(),
            );
        }
    }

    /// Waits until the predicate holds or a signal interrupts the task with `ERESTARTSYS`.
    ///
    /// The predicate must use synchronized state and must not sleep. Waiters enqueue before
    /// rechecking it, so a wake between the initial check and enqueue cannot be lost.
    pub fn wait_interruptible(&self, ready: impl FnMut() -> bool) -> Result {
        self.wait(None, ready).map(|_| ())
    }

    /// Waits with a bound in jiffies. Returns 0 on timeout and at least 1 if the predicate holds.
    /// Signals interrupt the wait with `ERESTARTSYS`.
    pub fn wait_interruptible_timeout(
        &self,
        jiffies: u32,
        ready: impl FnMut() -> bool,
    ) -> Result<u32> {
        let maximum = u32::try_from(isize::MAX - 1).unwrap_or(u32::MAX);
        self.wait(Some(jiffies.min(maximum)), ready)
    }

    fn wait(&self, mut remaining: Option<u32>, mut ready: impl FnMut() -> bool) -> Result<u32> {
        if ready() {
            return Ok(remaining.unwrap_or(1).max(1));
        }
        if remaining == Some(0) {
            return Ok(0);
        }
        let entry = Opaque::<bindings::wait_queue_entry>::uninit();
        // SAFETY: the entry's stack address stays fixed for the entire time it can be queued.
        unsafe { bindings::init_wait_entry(entry.get(), 0) };
        loop {
            // SAFETY: the queue and entry are live. This queues the current task before testing.
            let interrupted = unsafe {
                bindings::prepare_to_wait_event(
                    self.head.get(),
                    entry.get(),
                    bindings::TASK_INTERRUPTIBLE as _,
                )
            };
            let done = if ready() {
                Ok(remaining.unwrap_or(1).max(1))
            } else if remaining == Some(0) {
                Ok(0)
            } else if interrupted != 0 {
                Err(Error::from_errno(interrupted as i32))
            } else {
                // SAFETY: prepare_to_wait_event set the task state and linked the stack entry.
                unsafe {
                    if let Some(jiffies) = remaining.as_mut() {
                        *jiffies = bindings::schedule_timeout(*jiffies as _) as u32;
                    } else {
                        bindings::schedule();
                    }
                }
                continue;
            };
            // SAFETY: removes the entry if still linked and restores TASK_RUNNING on every exit.
            unsafe { bindings::finish_wait(self.head.get(), entry.get()) };
            return done;
        }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Pinned kernel thread workers and their work items.

use crate::bindings;
use core::{
    ffi::CStr,
    marker::PhantomData,
    ptr::{
        self,
        NonNull, //
    }, //
};
use kernel::{
    error::{
        from_err_ptr,
        to_result, //
    },
    prelude::*, //
};

/// A worker whose storage is embedded in an owning allocation.
pub struct Worker<'a>(
    NonNull<bindings::kthread_worker>,
    PhantomData<&'a bindings::kthread_worker>,
);

/// A work item initialized at its permanent address.
pub struct Work<'a>(
    NonNull<bindings::kthread_work>,
    PhantomData<&'a bindings::kthread_work>,
);

/// A stopped-until-woken thread that runs a CPU-affine worker.
pub struct Thread(NonNull<bindings::task_struct>);

impl<'a> Worker<'a> {
    /// Initializes the worker with a permanent lockdep key.
    ///
    /// # Safety
    /// `raw` must be exclusively owned, pinned and unused. The key must be live forever.
    #[inline]
    pub unsafe fn init(
        raw: NonNull<bindings::kthread_worker>,
        name: &'static CStr,
        key: *mut bindings::lock_class_key,
    ) {
        // SAFETY: The caller provides idle pinned storage and a permanent key and name.
        unsafe { bindings::__kthread_init_worker(raw.as_ptr(), name.as_ptr().cast(), key) };
    }

    /// Borrows a live initialized worker.
    ///
    /// # Safety
    /// The worker and all queued work must be pinned and remain live for their use by the thread.
    #[inline(always)]
    pub unsafe fn from_raw(raw: NonNull<bindings::kthread_worker>) -> Self {
        Self(raw, PhantomData)
    }

    /// Creates the worker thread without waking it.
    ///
    /// # Safety
    /// The worker must stay live until the thread stops. The C format must correspond to one
    /// integer argument, and the owner must stop the thread before freeing the worker.
    #[inline]
    pub unsafe fn create_thread(&self, format: &CStr, cpu: i32) -> Result<Thread> {
        // SAFETY: The format and worker's lifetime are checked by the caller.
        let task = from_err_ptr(unsafe {
            bindings::kthread_create_on_node(
                Some(bindings::kthread_worker_fn),
                self.0.as_ptr().cast(),
                -1,
                format.as_ptr().cast(),
                cpu,
            )
        })?;
        NonNull::new(task).map(Thread).ok_or(ENOMEM)
    }

    /// Queues an initialized item. Returns false if it was already pending.
    ///
    /// # Safety
    /// All submissions of this item must use this worker until it is drained and reinitialized.
    /// The worker, item, callback and all data the callback accesses must stay live, and
    /// the worker and item must stay pinned, until the final synchronous cancel or drain
    /// has completed. Stop new submissions and wait for in-flight submitters to leave before
    /// starting that final synchronization. Do not call from NMI context.
    #[inline]
    pub unsafe fn queue(&self, work: &Work<'_>) -> bool {
        // SAFETY: The caller guarantees single-worker binding and asynchronous lifetime.
        unsafe { bindings::kthread_queue_work(self.0.as_ptr(), work.0.as_ptr()) }
    }

    /// Flushes the entire worker in process context, outside its own thread.
    #[inline]
    pub fn flush(&self) {
        // SAFETY: The worker is initialized and pinned until the flush returns.
        unsafe { bindings::kthread_flush_worker(self.0.as_ptr()) };
    }
}

impl<'a> Work<'a> {
    /// Initializes an idle item with its worker-context callback.
    ///
    /// # Safety
    /// The address must be pinned and unused until published, and the callback must stay live
    /// until the item has been cancelled or drained.
    #[inline]
    pub unsafe fn init(
        raw: NonNull<bindings::kthread_work>,
        run: unsafe extern "C" fn(*mut bindings::kthread_work),
    ) {
        // SAFETY: kthread_init_work zeroes the item and initializes its self-linked list head.
        unsafe {
            raw.as_ptr().write_bytes(0, 1);
            let node = ptr::addr_of_mut!((*raw.as_ptr()).node);
            node.write(bindings::list_head {
                next: node,
                prev: node,
            });
            ptr::addr_of_mut!((*raw.as_ptr()).func).write(Some(run));
        }
    }

    /// Borrows an initialized, pinned work item.
    ///
    /// # Safety
    /// The item must stay live until its owner has drained all uses.
    #[inline]
    pub unsafe fn from_raw(raw: NonNull<bindings::kthread_work>) -> Self {
        Self(raw, PhantomData)
    }

    /// Cancels pending work and waits for an in-progress invocation.
    #[inline]
    pub fn cancel_sync(&self) {
        // SAFETY: The caller is in process context and does not free the item during cancellation.
        unsafe { bindings::kthread_cancel_work_sync(self.0.as_ptr()) };
    }
}

impl Thread {
    /// Sets the original in-kernel FIFO scheduling priority before binding the thread.
    #[inline]
    pub fn set_fifo(&self, priority: i32) -> Result {
        let param = bindings::sched_param {
            sched_priority: priority,
        };
        // SAFETY: The task is live and the local parameter is exactly the kernel's C type.
        to_result(unsafe { bindings::sched_setscheduler_nocheck(self.0.as_ptr(), 1, &param) })
    }

    /// Binds a not-yet-woken thread to a CPU mask.
    ///
    /// # Safety
    /// `mask` must point to a stable full kernel CPU mask, and this thread must not have run.
    #[inline]
    pub unsafe fn bind(&self, mask: *const bindings::cpumask) {
        // SAFETY: The caller supplies a stable mask and the thread is initially stopped.
        unsafe { bindings::kthread_bind_mask(self.0.as_ptr(), mask) };
    }

    /// Makes the worker thread runnable.
    #[inline]
    pub fn wake(&self) {
        // SAFETY: The owner has initialized the worker and holds its thread handle.
        unsafe { bindings::wake_up_process(self.0.as_ptr()) };
    }

    /// Hands off ownership to a C field. Recover exactly once with `from_raw`.
    #[inline]
    pub fn into_raw(self) -> *mut bindings::task_struct {
        let raw = self.0.as_ptr();
        core::mem::forget(self);
        raw
    }

    /// Recovers a thread handed off by `into_raw`.
    ///
    /// # Safety
    /// The caller owns the live thread and is the only owner recovering it.
    #[inline]
    pub unsafe fn from_raw(raw: NonNull<bindings::task_struct>) -> Self {
        Self(raw)
    }
}

impl Drop for Thread {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: The owner only drops the handle once and the worker remains pinned until stop.
        unsafe { bindings::kthread_stop(self.0.as_ptr()) };
    }
}

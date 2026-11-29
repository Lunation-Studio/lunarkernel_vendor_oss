// SPDX-License-Identifier: GPL-2.0

//! Borrowed IRQ work items embedded in pinned driver or scheduler state.

use crate::bindings;
use core::{
    marker::PhantomData,
    ptr::{
        self,
        NonNull, //
    }, //
};

/// A live IRQ work item. Its owner must drain it before freeing the backing allocation.
pub struct IrqWork<'a>(
    NonNull<bindings::irq_work>,
    PhantomData<&'a bindings::irq_work>,
);

impl<'a> IrqWork<'a> {
    /// Initializes a normal IRQ work item before publication.
    ///
    /// # Safety
    /// The storage must be exclusively owned and not pending, and must stay pinned until
    /// drained. The callback must be valid in IRQ context for the item's lifetime.
    #[inline]
    pub unsafe fn init(
        raw: NonNull<bindings::irq_work>,
        run: unsafe extern "C" fn(*mut bindings::irq_work),
    ) {
        // SAFETY: IRQ_WORK_INIT zeroes the node flags and wait task and sets the callback.
        unsafe {
            raw.as_ptr().write_bytes(0, 1);
            ptr::addr_of_mut!((*raw.as_ptr()).func).write(Some(run));
        }
    }

    /// Initializes work that runs in hard IRQ context, including on PREEMPT_RT.
    ///
    /// # Safety
    /// The requirements of [`Self::init`] apply. The callback must be safe in hard IRQ context.
    #[inline]
    pub unsafe fn init_hard(
        raw: NonNull<bindings::irq_work>,
        run: unsafe extern "C" fn(*mut bindings::irq_work),
    ) {
        // SAFETY: Exclusive initialization also permits setting the active flags union member.
        unsafe {
            Self::init(raw, run);
            ptr::addr_of_mut!((*raw.as_ptr()).node.__bindgen_anon_1.u_flags)
                .write(bindings::lunar_irq_work_flag_LUNAR_IRQ_WORK_HARD as _);
        }
    }

    /// Borrows an initialized item whose owner excludes destruction.
    ///
    /// # Safety
    /// The item and callback must remain live and pinned for the entire borrow.
    #[inline(always)]
    pub unsafe fn from_raw(raw: NonNull<bindings::irq_work>) -> Self {
        Self(raw, PhantomData)
    }

    /// Queues the item on the current CPU, without waiting for it to run.
    ///
    /// # Safety
    /// The item must remain initialized and pinned, and its callback and callback data must
    /// remain live until asynchronous completion, even if this borrow has already ended.
    /// Stop new submissions and wait for in-flight submitters before synchronizing. One
    /// `sync` proves completion if the item cannot be requeued to a different CPU while
    /// another invocation is still being processed. With overlapping invocations, BUSY can
    /// clear before all callbacks have returned. Wait for them with additional synchronization.
    #[inline(always)]
    pub unsafe fn queue(&self) -> bool {
        // SAFETY: The caller guarantees asynchronous lifetime and synchronization.
        unsafe { bindings::irq_work_queue(self.0.as_ptr()) }
    }

    /// Waits for the IRQ work's busy bit to clear. Call in process context with IRQs enabled.
    /// See [`Self::queue`] for when this suffices to drain the item.
    #[inline]
    pub fn sync(&self) {
        // SAFETY: The work is live and the owner excludes racing teardown.
        unsafe { bindings::irq_work_sync(self.0.as_ptr()) };
    }
}

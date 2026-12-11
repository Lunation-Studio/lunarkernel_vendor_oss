// SPDX-License-Identifier: GPL-2.0

//! eventfd contexts that a feature signals, and a slot that swaps them under RCU.
//!
//! ```ignore
//! // C: ctx = eventfd_ctx_fdget(fd); if (IS_ERR(ctx)) return PTR_ERR(ctx);
//! // C: old = xchg(&slot, ctx); if (old) { synchronize_rcu(); eventfd_ctx_put(old); }
//! static PRESSURE: EventfdSlot = EventfdSlot::new();
//!
//! let event = Eventfd::get(fd)?;
//! drop(PRESSURE.replace(Some(event)));
//!
//! // C: rcu_read_lock(); ctx = rcu_dereference(slot); if (ctx) eventfd_signal(ctx);
//! // C: rcu_read_unlock();
//! PRESSURE.signal();
//! ```

use crate::bindings;
use crate::error::{
    from_err_ptr,
    Result, //
};
use core::ptr::{
    self,
    NonNull, //
};
use core::sync::atomic::{
    AtomicPtr,
    Ordering, //
};

/// A reference to an eventfd context (`struct eventfd_ctx`). Dropping it puts the reference.
pub struct Eventfd(NonNull<bindings::eventfd_ctx>);

// SAFETY: an eventfd reference may be put, and the context signalled, from any task.
unsafe impl Send for Eventfd {}

// SAFETY: signalling takes the context's own lock; nothing else is exposed.
unsafe impl Sync for Eventfd {}

impl Eventfd {
    /// Takes a reference to the eventfd behind the caller's file descriptor `fd` (C
    /// `eventfd_ctx_fdget()`). Process context.
    pub fn get(fd: i32) -> Result<Self> {
        // SAFETY: fdget looks the descriptor up in current's table and checks its type.
        let ctx = from_err_ptr(unsafe { bindings::eventfd_get(fd) })?;
        NonNull::new(ctx)
            .map(Self)
            .ok_or(crate::error::code::EINVAL)
    }

    /// Adds one to the counter and wakes the readers (C `eventfd_signal()`). Any context.
    pub fn signal(&self) {
        // SAFETY: this value holds a reference to the context.
        unsafe { bindings::eventfd_signal(self.0.as_ptr()) };
    }
}

impl Drop for Eventfd {
    fn drop(&mut self) {
        // SAFETY: this value owns the reference and does not use it afterwards.
        unsafe { bindings::eventfd_put(self.0.as_ptr()) };
    }
}

/// An eventfd that one task sets and any context signals.
///
/// [`signal`](Self::signal) reads the slot under RCU; [`replace`](Self::replace) waits for an
/// RCU grace period before it hands back the old eventfd, so no reader still uses it.
pub struct EventfdSlot(AtomicPtr<bindings::eventfd_ctx>);

impl EventfdSlot {
    /// An empty slot.
    pub const fn new() -> Self {
        Self(AtomicPtr::new(ptr::null_mut()))
    }

    /// Puts `event` in the slot and returns the eventfd it held. When there was one, waits for
    /// an RCU grace period first (C `synchronize_rcu()`), so call it in process context.
    pub fn replace(&self, event: Option<Eventfd>) -> Option<Eventfd> {
        let new = match event {
            Some(event) => {
                let ptr = event.0.as_ptr();
                core::mem::forget(event);
                ptr
            }
            None => ptr::null_mut(),
        };
        // Release publishes the context to readers, as rcu_assign_pointer.
        let old = NonNull::new(self.0.swap(new, Ordering::AcqRel))?;
        // SAFETY: process context, as documented; waits for the readers of the old pointer.
        unsafe { bindings::synchronize_rcu() };
        Some(Eventfd(old))
    }

    /// Signals the eventfd in the slot, if any; returns whether there was one. Any context.
    pub fn signal(&self) -> bool {
        let _rcu = crate::sync::rcu::read_lock();
        // Acquire pairs with replace's release, as rcu_dereference.
        let ctx = self.0.load(Ordering::Acquire);
        if ctx.is_null() {
            return false;
        }
        // SAFETY: replace waits for a grace period before the reference it held is put, and
        // this read section began before that wait could end.
        unsafe { bindings::eventfd_signal(ctx) };
        true
    }
}

impl Drop for EventfdSlot {
    fn drop(&mut self) {
        // No reader is left: signal borrows the slot.
        let ctx = *self.0.get_mut();
        if !ctx.is_null() {
            // SAFETY: the slot owned this reference.
            unsafe { bindings::eventfd_put(ctx) };
        }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Typed owners of embedded kernel timers.

use crate::bindings;
use core::{
    marker::PhantomData,
    ptr::NonNull, //
};
use kernel::{
    str::CStr,
    time::Jiffies,
    types::Opaque, //
};

/// Driver data that embeds one `timer_list` at a fixed offset.
///
/// # Safety
/// `OFFSET` must locate the aligned, disjoint timer field in `Self`. The owner stays at its
/// initialized address until synchronous shutdown. Expiration runs in softirq context.
pub unsafe trait TimerOwner: Sized {
    /// Byte offset of the timer field within the owner.
    const OFFSET: usize;

    /// The timer is live and the owner remains allocated through this callback.
    fn expire(owner: NonNull<Self>, timer: &Timer<Self>);
}

/// A view of the initialized `timer_list` embedded in `Owner`.
#[repr(transparent)]
pub struct Timer<Owner: TimerOwner>(Opaque<bindings::timer_list>, PhantomData<fn() -> Owner>);

/// Permanent lockdep key shared by timers from one initialization site.
pub struct TimerKey(Opaque<bindings::lock_class_key>);

// SAFETY: The timer core handles lockdep keys shared between instances and CPUs.
unsafe impl Sync for TimerKey {}

impl TimerKey {
    /// Allocates static storage for a timer class key.
    pub const fn new() -> Self {
        Self(Opaque::zeroed())
    }
}

impl Default for TimerKey {
    fn default() -> Self {
        Self::new()
    }
}

impl<Owner: TimerOwner> Timer<Owner> {
    /// Initializes the timer in an address-stable owner.
    ///
    /// # Safety
    /// The timer field is exclusively owned and unpublished. The owner must be pinned and
    /// shut the timer down synchronously before it (or its callback code) can be freed.
    pub unsafe fn init(owner: NonNull<Owner>, name: &'static CStr, key: &'static TimerKey) {
        // SAFETY: The trait locates the timer. The caller grants exclusive setup access.
        unsafe {
            bindings::timer_init_key(
                owner.as_ptr().byte_add(Owner::OFFSET).cast(),
                Some(expire::<Owner>),
                0,
                name.as_char_ptr(),
                key.0.get(),
            );
        }
    }

    /// Borrows the live timer from its owner.
    ///
    /// # Safety
    /// The owner and its initialized timer must remain alive for the borrow.
    pub unsafe fn of<'a>(owner: NonNull<Owner>) -> &'a Self {
        // SAFETY: The owner contract identifies the embedded timer and retains its storage.
        unsafe { &*owner.as_ptr().byte_add(Owner::OFFSET).cast::<Self>() }
    }

    /// Schedules an expiration relative to current jiffies, including across wraparound.
    pub fn arm_after(&self, delay: Jiffies) {
        // SAFETY: The timer remains initialized. mod_timer serializes updates with the timer core.
        unsafe {
            bindings::mod_timer(
                self.0.get(),
                (super::time::jiffies64() as crate::ffi::c_ulong).wrapping_add(delay),
            )
        };
    }

    /// Cancels and waits for expiration to finish. The caller prevents concurrent rearming.
    /// Call outside softirq with any lock needed by the callback released.
    pub fn delete_sync(&self) {
        // SAFETY: The timer remains initialized throughout the synchronous deletion.
        unsafe { bindings::timer_delete_sync(self.0.get()) };
    }

    /// Cancels, drains and permanently prevents further rearming.
    /// Call outside softirq with any lock needed by the callback released.
    pub fn shutdown_sync(&self) {
        // SAFETY: The owner retains the timer until all callback access has stopped.
        unsafe { bindings::timer_shutdown_sync(self.0.get()) };
    }
}

unsafe extern "C" fn expire<Owner: TimerOwner>(timer: *mut bindings::timer_list) {
    // SAFETY: The registered owner is address-stable until shutdown. The offset comes from
    // TimerOwner and the kernel retains the timer through this call.
    unsafe {
        let owner = NonNull::new_unchecked(timer.byte_sub(Owner::OFFSET).cast::<Owner>());
        Owner::expire(owner, &*timer.cast::<Timer<Owner>>());
    }
}

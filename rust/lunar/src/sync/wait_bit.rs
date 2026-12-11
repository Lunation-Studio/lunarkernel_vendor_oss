// SPDX-License-Identifier: GPL-2.0

//! Waiting for a bit of a word to clear, or for a condition on a variable (android16-6.12,
//! `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`).
//!
//! ```ignore
//! // C: if (test_bit(FAULT, &slot->flags)) {
//! //            unlock(slot);
//! //            wait_on_bit(&slot->flags, FAULT, TASK_UNINTERRUPTIBLE);
//! //    }
//! //    ...
//! //    clear_bit(FAULT, &slot->flags);   /* or a plain store under the slot lock */
//! //    smp_mb();
//! //    wake_up_bit(&slot->flags, FAULT);
//! lunar::sync::wait_on_bit(&slot.flags, FAULT);
//! // ...
//! slot.flags.fetch_and(!(1 << FAULT), Ordering::Release);
//! lunar::sync::wake_up_bit(&slot.flags, FAULT);
//! ```

use crate::{
    bindings,
    time::Jiffies, //
};
use core::{
    ptr::addr_of_mut,
    sync::atomic::{
        fence,
        AtomicUsize,
        Ordering, //
    }, //
};
use kernel::types::Opaque;

// C MAX_SCHEDULE_TIMEOUT (LONG_MAX): a longer timeout means the same.
const MAX_TIMEOUT: Jiffies = crate::ffi::c_long::MAX as Jiffies;

/// Sleeps, uninterruptibly, until bit `bit` of `word` is clear (C `wait_on_bit(word, bit,
/// TASK_UNINTERRUPTIBLE)`). Returns at once when it is clear already; reads after the return
/// see what was written before the bit was cleared. A bit number past the word never waits.
/// May sleep.
#[inline]
pub fn wait_on_bit(word: &AtomicUsize, bit: u32) {
    let Some(mask) = 1usize.checked_shl(bit) else {
        return;
    };
    if word.load(Ordering::Acquire) & mask == 0 {
        return;
    }
    // SAFETY: the word is live for the call and bit is inside it; bit_wait is the kernel's
    // own action for this wait, and the mode is a valid task state.
    unsafe {
        bindings::out_of_line_wait_on_bit(
            word.as_ptr().cast(),
            bit as i32,
            Some(bindings::bit_wait),
            bindings::TASK_UNINTERRUPTIBLE,
        );
    }
}

/// Wakes the tasks waiting in [`wait_on_bit`] for bit `bit` of `word` (C `smp_mb()` and
/// `wake_up_bit()`). Clear the bit first; the full barrier here orders the clear before the
/// check for waiters, so a waiter that is about to sleep sees the bit clear or gets woken.
/// A bit number past the word wakes nobody.
#[inline]
pub fn wake_up_bit(word: &AtomicUsize, bit: u32) {
    if bit >= usize::BITS {
        return;
    }
    fence(Ordering::SeqCst);
    // SAFETY: the word is live for the call; wake_up_bit only uses its address as a key.
    unsafe { bindings::wake_up_bit(word.as_ptr().cast(), bit as i32) };
}

/// Sleeps, uninterruptibly, until `cond()` holds or `timeout` jiffies have passed (C
/// `wait_var_event_timeout(var, cond, timeout)` in `TASK_UNINTERRUPTIBLE`). Returns whether
/// `cond()` held: true at once when it holds already, false once the time is up and it still
/// does not. The task queues itself on the wait queue of `var`'s address before each check, so
/// a [`wake_up_var`] after the change that makes `cond()` true is never lost. `cond()` runs with
/// the task state set, so it must not sleep; read the variable in it with at least acquire
/// ordering if more data comes with the change. May sleep.
///
/// ```ignore
/// // C: while (!wait_var_event_timeout(&nr_io, !atomic_read_acquire(&nr_io), 30 * HZ))
/// //            pr_warn("waiting for %d I/Os\n", atomic_read(&nr_io));
/// let idle = || nr_io.load(Ordering::Acquire) == 0;
/// while !lunar::sync::wait_var_timeout(&nr_io, msecs_to_jiffies(30_000), idle) {
///     pr_warn!("waiting for {} I/Os\n", nr_io.load(Ordering::Relaxed));
/// }
/// ```
pub fn wait_var_timeout(
    var: &AtomicUsize,
    timeout: Jiffies,
    mut cond: impl FnMut() -> bool,
) -> bool {
    if cond() {
        return true;
    }
    let mut left = timeout.min(MAX_TIMEOUT) as crate::ffi::c_long;
    if left == 0 {
        return false;
    }
    let entry = Opaque::<bindings::wait_bit_queue_entry>::uninit();
    // SAFETY: the queue is the kernel's hashed queue of the address, which lives for good; the
    // entry stays at its stack address until finish_wait below unlinks it.
    let (head, link) = unsafe {
        bindings::init_wait_var_entry(entry.get(), var.as_ptr().cast(), 0);
        (
            bindings::__var_waitqueue(var.as_ptr().cast()),
            addr_of_mut!((*entry.get()).wq_entry),
        )
    };
    let held = loop {
        // SAFETY: the queue and the entry are live; this queues the task and sets its state
        // before cond() is read. An uninterruptible wait has no signal to report.
        unsafe { bindings::prepare_to_wait_event(head, link, bindings::TASK_UNINTERRUPTIBLE as _) };
        if cond() {
            break true;
        }
        if left == 0 {
            break false;
        }
        // SAFETY: prepare_to_wait_event set the task state and linked the entry.
        left = unsafe { bindings::schedule_timeout(left) };
    };
    // SAFETY: unlinks the entry if a wake did not, and sets the task running again.
    unsafe { bindings::finish_wait(head, link) };
    held
}

/// Wakes the tasks waiting in [`wait_var_timeout`] on `var` (C `smp_mb()` and `wake_up_var()`).
/// Make the change first; the full barrier here orders it before the check for waiters. Only
/// the address of `var` is used, never its contents, so a waiter may free the variable as soon
/// as it sees the change: call it with a reference that the waiter cannot free, such as one held
/// through an `Arc` of the waker.
///
/// ```ignore
/// // C: if (atomic_dec_and_test(&nr_io))
/// //            wake_up_var(&nr_io);
/// if nr_io.fetch_sub(1, Ordering::SeqCst) == 1 {
///     lunar::sync::wake_up_var(&nr_io);
/// }
/// ```
#[inline]
pub fn wake_up_var(var: &AtomicUsize) {
    fence(Ordering::SeqCst);
    // SAFETY: wake_up_var only hashes the address to find the queue and wakes its entries for
    // that address.
    unsafe { bindings::wake_up_var(var.as_ptr().cast()) };
}

// SPDX-License-Identifier: GPL-2.0

//! Counted references to user accounting structures (`struct user_struct`).

use super::{
    Kuid,
    Task, //
};
use crate::bindings;
use core::ptr::NonNull;

/// One reference to the accounting structure of a user (`struct user_struct`), which the kernel
/// keeps per UID while any task, file or reference uses it. Dropping it is C `free_uid()`.
///
/// [`find`](Self::find) and the drop take the kernel's UID hash lock (`spin_lock_irqsave()`), so
/// neither may run in NMI context, nor, with `PREEMPT_RT`, in hard interrupt context or under a
/// raw spinlock such as the run-queue lock. A task's final free meets this, so a value that the
/// task owns through [`task_ext!`](crate::core::ext::task_ext) may hold a `UserRef`.
///
/// ```ignore
/// use lunar::task::UserRef;
///
/// let user = UserRef::from_task(task); // C: rcu_read_lock(); u = get_uid(__task_cred(task)->user);
///                                      //    rcu_read_unlock();
/// if let Some(other) = UserRef::find(user.uid()) { // C: other = find_user(u->uid);
///     // ...
/// }                                    // C: free_uid(other); free_uid(u);
/// ```
pub struct UserRef(NonNull<bindings::user_struct>);

// SAFETY: the reference count is atomic and `free_uid()` may run on any CPU (within the contexts
// documented above); the only field read through a shared reference, the UID, never changes.
unsafe impl Send for UserRef {}

// SAFETY: see `Send`; `&UserRef` only reads the constant UID.
unsafe impl Sync for UserRef {}

impl UserRef {
    /// The user with `uid`, if the kernel has one (C `find_user()`).
    #[inline]
    pub fn find(uid: Kuid) -> Option<Self> {
        // SAFETY: `find_user()` takes the UID hash lock itself and returns a counted reference
        // or NULL.
        NonNull::new(unsafe { bindings::find_user(uid.into_raw()) }).map(Self)
    }

    /// The real user of `task` (C `get_uid(__task_cred(task)->user)` under the RCU read lock).
    #[inline]
    pub fn from_task(task: &Task) -> Self {
        // SAFETY: the borrow keeps the task allocated; the helper reads its real credentials
        // under RCU and returns their user with one more reference. Credentials always have a
        // user, so the result is not NULL.
        Self(unsafe { NonNull::new_unchecked(bindings::user_get_from_task(task.as_ptr())) })
    }

    /// The user ID (`user->uid`).
    #[inline]
    pub fn uid(&self) -> Kuid {
        // SAFETY: the reference keeps the structure allocated; `uid` is set when it is created
        // and never changes.
        Kuid::from_raw(unsafe { (*self.0.as_ptr()).uid })
    }
}

impl Drop for UserRef {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: this owns one reference, which `free_uid()` drops.
        unsafe { bindings::free_uid(self.0.as_ptr()) };
    }
}

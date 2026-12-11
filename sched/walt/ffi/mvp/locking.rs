// SPDX-License-Identifier: GPL-2.0-only

//! The mutex waiter list of the list-add hook, MVP task state and the hook's registration.

use core::marker::PhantomData;
use lunar::bindings::{
    list_head,
    mutex,
    mutex_waiter, //
};

use crate::ffi::generated as c;

pub(crate) use crate::ffi::boost::disabled;

/// The arguments of one call of the list-add hook, valid for that call only.
pub(crate) struct ListAdd<'a> {
    lock: *mut mutex,
    waiter: *mut mutex_waiter,
    list: *mut list_head,
    already_on_list: *mut bool,
    _call: PhantomData<&'a mut ()>,
}

impl<'a> ListAdd<'a> {
    /// The call's arguments if the lock, waiter and list are all given (C non-NULL).
    pub(crate) fn checked(self) -> Option<Waiters<'a>> {
        if self.lock.is_null() || self.waiter.is_null() || self.list.is_null() {
            return None;
        }
        Some(Waiters {
            lock: self.lock,
            waiter: self.waiter,
            list: self.list,
            already_on_list: self.already_on_list,
            _call: PhantomData,
        })
    }
}

/// The list-add hook's arguments, all given: the lock's waiters and the new waiter.
pub(crate) struct Waiters<'a> {
    #[cfg_attr(
        not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS),
        expect(dead_code, reason = "only the OEM hook takes the lock")
    )]
    lock: *mut mutex,
    waiter: *mut mutex_waiter,
    list: *mut list_head,
    already_on_list: *mut bool,
    _call: PhantomData<&'a mut ()>,
}

impl<'a> Waiters<'a> {
    /// Calls the OEM hook (C `walt_oem_mutex_waiter()`).
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    pub(crate) fn oem_waiter(&self) {
        // SAFETY: The hook's arguments are passed through unchanged, under the lock's wait_lock.
        unsafe { c::walt_mvp_oem_waiter(self.lock, self.waiter, self.list, self.already_on_list) };
    }

    /// C `*already_on_list`.
    pub(crate) fn already_on_list(&self) -> bool {
        // SAFETY: The hook's already_on_list is the caller's live stack local.
        unsafe { self.already_on_list.read() }
    }

    /// The first waiter on the list (C `list_first_entry()`), `None` on an empty list.
    pub(crate) fn first(&self) -> Option<Waiter<'a>> {
        self.after(self.list)
    }

    /// The waiter after `waiter` (C `list_next_entry()`), `None` at the list's end.
    pub(crate) fn next(&self, waiter: &Waiter<'a>) -> Option<Waiter<'a>> {
        self.after(waiter.0)
    }

    fn after(&self, entry: *mut list_head) -> Option<Waiter<'a>> {
        // SAFETY: The caller of the hook holds the lock's wait_lock, so the list and its nodes
        // stay linked for the call.
        let next = unsafe { (*entry).next };
        (next != self.list).then_some(Waiter(next, PhantomData))
    }

    /// Links the new waiter before `waiter` (C `list_add(&waiter->list, pos->list.prev)`) and
    /// sets `*already_on_list`.
    pub(crate) fn insert_before(self, waiter: Waiter<'a>) {
        // SAFETY: Under the wait_lock, the new waiter is not linked yet and waiter is on the
        // list. Linking it and setting the caller's flag go together, as the hook requires.
        unsafe {
            c::walt_mvp_waiter_add(self.waiter, waiter.0);
            self.already_on_list.write(true);
        }
    }
}

/// A waiter on the lock's list during one call of the hook.
pub(crate) struct Waiter<'a>(*mut list_head, PhantomData<&'a ()>);

impl Waiter<'_> {
    /// Whether the waiting task is an MVP task (C `is_mvp()` of its `walt_task_struct`).
    pub(crate) fn is_mvp(&self) -> bool {
        // SAFETY: The waiter is linked under the wait_lock, and its task sleeps on the mutex.
        unsafe { c::walt_mvp_task_is_mvp(c::walt_mvp_waiter_task(self.0)) }
    }
}

/// The data of the hook, which needs none (C NULL).
static PROBE: () = ();

/// Whether the current task is an MVP task.
pub(crate) fn current_is_mvp() -> bool {
    let task = lunar::task::current().as_ptr();
    // SAFETY: The current task and its vendor data are live.
    unsafe { c::walt_mvp_task_is_mvp(task.cast()) }
}

/// Registers the hook; as in the C, a failure is ignored and the hook stays for good.
pub(crate) fn register() {
    if let Ok(registration) = alter_mutex_list_add::register(&PROBE) {
        core::mem::forget(registration);
    }
}

#[lunar::hook(android_vh_alter_mutex_list_add)]
fn alter_mutex_list_add(
    _data: &(),
    lock: *mut mutex,
    waiter: *mut mutex_waiter,
    list: *mut list_head,
    already_on_list: *mut bool,
) {
    crate::mvp::locking::list_add(ListAdd {
        lock,
        waiter,
        list,
        already_on_list,
        _call: PhantomData,
    });
}

/// Installs the hook that queues MVP tasks' mutex waiters first.
///
/// # Safety
/// Only WALT's initialization calls this, once.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_mvp_lock_ordering_init() {
    crate::mvp::locking::init();
}

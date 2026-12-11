// SPDX-License-Identifier: GPL-2.0-only

//! The places of the policy table, the C context of a placement, the call of a policy and the
//! bodies of `walt_policy_register()` and `walt_policy_unregister()` (`ffi/policy.c`).

use core::{
    marker::PhantomData,
    ptr::{
        addr_of,
        null_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicPtr,
        Ordering::{
            Acquire,
            Relaxed,
            Release, //
        }, //
    }, //
};
use lunar::{
    ffi::{
        c_char,
        c_int, //
    },
    prelude::*,
    sync::rcu::Guard, //
};

use super::generated as c;
use crate::policy::{
    Wake,
    SLOTS, //
};

/// The `struct walt_policy` of a provider, which it keeps, unchanged, until it unregisters:
/// only the entry of `walt_policy_register()` makes one, from the caller's promise.
pub(crate) struct Registrant(NonNull<c::walt_policy>);

impl Registrant {
    /// The address that names the policy in the table.
    pub(crate) fn handle(&self) -> Handle {
        Handle(self.0.as_ptr())
    }
}

/// The address of a `struct walt_policy`, which the table only compares: the entry of
/// `walt_policy_unregister()` makes one from any pointer.
#[derive(Clone, Copy)]
pub(crate) struct Handle(*const c::walt_policy);

/// The policy of a place, as an RCU read section found it: unregistering waits for the section,
/// so the provider keeps the struct and `select_cpu` while this borrow lasts.
#[derive(Clone, Copy)]
pub(crate) struct Provider<'a> {
    policy: NonNull<c::walt_policy>,
    _rcu: PhantomData<&'a Guard>,
}

impl Provider<'_> {
    /// Asks the policy (C `policy->select_cpu(ctx)`); -1 without `select_cpu`.
    #[inline(always)]
    pub(crate) fn select_cpu(self, ctx: &Ctx) -> c_int {
        // SAFETY: The provider keeps the struct, unchanged, while it is registered, and it
        // stays registered until this RCU read section ends.
        let select_cpu = unsafe { addr_of!((*self.policy.as_ptr()).select_cpu).read() };
        if select_cpu.is_none() {
            return -1;
        }
        // SAFETY: The provider keeps the code of select_cpu as long as the struct, and its
        // contract allows the context of the placement hook, the only caller (`select()`):
        // p->pi_lock held, interrupts off, RCU read side. ctx lives for the call.
        unsafe { c::walt_policy_call(select_cpu, &ctx.0) }
    }

    /// The name of the policy.
    #[inline(always)]
    fn name(self) -> *const c_char {
        // SAFETY: As in `select_cpu()`: the struct stays, unchanged, for this RCU read section.
        unsafe { addr_of!((*self.policy.as_ptr()).name).read() }
    }
}

/// The C context of a placement (`struct walt_policy_ctx`), which the walk builds once.
pub(crate) struct Ctx(c::walt_policy_ctx);

impl Ctx {
    #[inline(always)]
    pub(crate) fn new(wake: &Wake<'_>) -> Self {
        Self(c::walt_policy_ctx {
            task: wake.task.as_ptr(),
            candidates: wake.candidates.as_raw().cast_const(),
            prev_cpu: wake.prev,
            this_cpu: wake.this,
            sync: wake.sync,
            util: wake.util,
            min_util: wake.min_util,
        })
    }
}

/// The policy in each place (C `struct walt_policy __rcu *`), changed under the table's lock.
static PLACES: [AtomicPtr<c::walt_policy>; SLOTS] = [const { AtomicPtr::new(null_mut()) }; SLOTS];

/// Whether `slot` holds `policy`; under the table's lock.
pub(crate) fn holds(slot: usize, policy: Handle) -> bool {
    PLACES[slot].load(Relaxed).cast_const() == policy.0
}

/// Whether `slot` is free; under the table's lock.
pub(crate) fn empty(slot: usize) -> bool {
    PLACES[slot].load(Relaxed).is_null()
}

/// Puts `policy` into the free `slot` (C `rcu_assign_pointer()`); under the table's lock.
pub(crate) fn publish(slot: usize, policy: Registrant) {
    PLACES[slot].store(policy.0.as_ptr(), Release);
}

/// Frees `slot` (C `RCU_INIT_POINTER(p, NULL)`); under the table's lock, before
/// `synchronize_rcu()`.
pub(crate) fn clear(slot: usize) {
    PLACES[slot].store(null_mut(), Relaxed);
}

/// The policy in `slot` (C `rcu_dereference()`), for the read section of `_rcu`.
#[inline(always)]
pub(crate) fn provider<'a>(slot: usize, _rcu: &'a Guard) -> Option<Provider<'a>> {
    NonNull::new(PLACES[slot].load(Acquire)).map(|policy| Provider {
        policy,
        _rcu: PhantomData,
    })
}

/// C `local_clock()`, which is `sched_clock()` on arm64.
#[inline(always)]
pub(crate) fn clock() -> u64 {
    // SAFETY: The scheduler clock can be read in any context.
    unsafe { c::sched_clock() }
}

/// Says that WALT stopped asking `policy`, with `printk_deferred()`: the walk runs under
/// p->pi_lock, where printk() could take a runqueue lock.
#[cold]
pub(crate) fn warn_disabled(policy: Provider<'_>) {
    // SAFETY: The format takes one string, the name that the provider keeps, NUL-terminated,
    // while it is registered (`Provider`).
    unsafe {
        c::_printk_deferred(
            c"\x014sched_walt: policy %s disabled after 3 errors in 10 s\n"
                .as_ptr()
                .cast(),
            policy.name(),
        )
    };
}

/// The body of `walt_policy_register()`: `EINVAL` without a policy, a name or `select_cpu`.
///
/// # Safety
/// A non-NULL `policy` points to a `struct walt_policy` that the caller keeps, with its name and
/// the code of `select_cpu`, unchanged until `walt_policy_unregister()` returns.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_policy_register_rust(policy: *mut c::walt_policy) -> c_int {
    let Some(policy) = NonNull::new(policy) else {
        return EINVAL.to_errno();
    };
    // SAFETY: As the caller guarantees, the struct is valid.
    let (name, select_cpu) = unsafe {
        let policy = policy.as_ptr();
        (
            addr_of!((*policy).name).read(),
            addr_of!((*policy).select_cpu).read(),
        )
    };
    if name.is_null() || select_cpu.is_none() {
        return EINVAL.to_errno();
    }
    match crate::policy::register(Registrant(policy)) {
        Ok(()) => 0,
        Err(error) => error.to_errno(),
    }
}

/// The body of `walt_policy_unregister()`: it compares the address only, so any pointer is
/// fine.
#[no_mangle]
pub(crate) extern "C" fn walt_policy_unregister_rust(policy: *mut c::walt_policy) {
    if !policy.is_null() {
        crate::policy::unregister(Handle(policy.cast_const()));
    }
}

lunar::indirect_call! {
    walt_policy_call {
        glue: true,
    },
}

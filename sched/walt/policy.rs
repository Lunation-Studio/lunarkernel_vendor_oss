// SPDX-License-Identifier: GPL-2.0-only

//! The CPU placement policy table: kernel features register a policy with
//! `walt_policy_register()`, and the placement of a CFS task in select_task_rq_fair (wakeup,
//! fork, exec) asks the registered policies, in registration order, before it settles on
//! WALT's own choice.
#![deny(unsafe_code)]
use core::sync::atomic::{
    AtomicBool,
    AtomicU32,
    AtomicU64,
    Ordering::Relaxed, //
};
use lunar::{
    cpumask::Cpumask,
    ffi::c_int,
    prelude::*,
    sync::{
        rcu::{
            self,
            Guard, //
        },
        StaticRwsem, //
    },
    task::Task, //
};

use crate::ffi::{
    lb::Cpu,
    policy::{
        self as ffi,
        Ctx,
        Handle,
        Provider,
        Registrant, //
    }, //
};

/// The places in the table.
pub(crate) const SLOTS: usize = 8;

/// The errors after which WALT stops asking a policy.
const MAX_ERRORS: u32 = 3;

/// The window in which `MAX_ERRORS` errors turn a policy off, in ns.
const WINDOW_NS: u64 = 10_000_000_000;

/// The longest call of a policy that is not an error, in ns (checked only with lockdep).
#[cfg(CONFIG_LOCKDEP)]
const SLOW_NS: u64 = 50_000;

/// One placement (wakeup, fork or exec) as WALT asks the policies about it.
pub(crate) struct Wake<'a> {
    pub(crate) task: &'a Task,
    pub(crate) prev: c_int,
    pub(crate) this: c_int,
    pub(crate) candidates: &'a Cpumask,
    pub(crate) sync: bool,
    pub(crate) util: usize,
    pub(crate) min_util: usize,
}

/// WALT's state of one place: when its policy registered and the errors it made since.
struct Slot {
    /// The registration number of the policy in the place: a later registration has a larger
    /// one.
    order: AtomicU64,
    /// The errors in the current window.
    errors: AtomicU32,
    /// When the current window started (`local_clock()`).
    start: AtomicU64,
    /// Whether the policy made `MAX_ERRORS` errors in a window: WALT no longer asks it.
    off: AtomicBool,
}

impl Slot {
    const fn new() -> Self {
        Self {
            order: AtomicU64::new(0),
            errors: AtomicU32::new(0),
            start: AtomicU64::new(0),
            off: AtomicBool::new(false),
        }
    }

    /// Clears the state for a new policy, before the table publishes it.
    fn reset(&self, order: u64) {
        self.order.store(order, Relaxed);
        self.errors.store(0, Relaxed);
        self.start.store(0, Relaxed);
        self.off.store(false, Relaxed);
    }

    /// Counts an error at `now`; true for the error that turns the policy off. Several CPUs may
    /// count at once: a lost count only delays the end, and the swap turns it off once. Another
    /// CPU may have started the window a little after `now`: the signed age keeps that window.
    fn error(&self, now: u64) -> bool {
        let age = now.wrapping_sub(self.start.load(Relaxed)) as i64;
        let errors = if self.errors.load(Relaxed) == 0 || age > WINDOW_NS as i64 {
            self.start.store(now, Relaxed);
            self.errors.store(1, Relaxed);
            1
        } else {
            self.errors.fetch_add(1, Relaxed).saturating_add(1)
        };
        errors >= MAX_ERRORS && !self.off.swap(true, Relaxed)
    }
}

/// A policy that the walk asks, with WALT's state of its place and its registration number.
#[derive(Clone, Copy)]
struct Live<'a> {
    order: u64,
    state: &'static Slot,
    policy: Provider<'a>,
}

/// Serializes registration. A provider may register before WALT starts (a built-in WALT starts
/// at its first module load), so the lock initializes on first use.
static LOCK: StaticRwsem = StaticRwsem::new();

/// WALT's state of each place.
static STATE: [Slot; SLOTS] = [const { Slot::new() }; SLOTS];

/// The registrations so far, which number them.
static REGISTRATIONS: AtomicU64 = AtomicU64::new(0);

lunar::static_key! {
    /// Whether a place of the table holds a policy.
    POLICIES {},
}

/// The CPU that a registered policy picks for the placement that `wake` describes, if any: the
/// first valid answer of the policies, in registration order. Only the scheduler's placement
/// hook asks them (`ask`), under p->pi_lock. Without a policy, one static branch, and `wake` is
/// not called.
#[inline]
pub(crate) fn select<'a>(ask: bool, wake: impl FnOnce() -> Wake<'a>, rcu: &Guard) -> Option<Cpu> {
    if !POLICIES.unlikely() || !ask {
        return None;
    }
    consult(&wake(), rcu)
}

#[inline(never)]
fn consult(wake: &Wake<'_>, rcu: &Guard) -> Option<Cpu> {
    // The live policies by place, then asked in registration order: a place freed and taken
    // again holds a later number. No index, so no bounds check on this path.
    let mut live: [Option<Live<'_>>; SLOTS] = [None; SLOTS];
    for (entry, (slot, state)) in live.iter_mut().zip(STATE.iter().enumerate()) {
        if state.off.load(Relaxed) {
            continue;
        }
        let Some(policy) = ffi::provider(slot, rcu) else {
            continue;
        };
        // The acquire load of the place orders this after the reset of the registration.
        *entry = Some(Live {
            order: state.order.load(Relaxed),
            state,
            policy,
        });
    }
    let mut ctx = None;
    let mut last = 0;
    while let Some(entry) = live
        .iter()
        .flatten()
        .filter(|entry| entry.order > last)
        .min_by_key(|entry| entry.order)
    {
        last = entry.order;
        let ctx = ctx.get_or_insert_with(|| Ctx::new(wake));
        #[cfg(CONFIG_LOCKDEP)]
        let started = ffi::clock();
        let answer = entry.policy.select_cpu(ctx);
        let cpu =
            Cpu::from_raw(answer).filter(|cpu| wake.candidates.test(cpu.id()) && cpu.active());
        // A negative answer passes to the next policy; any other CPU must be valid.
        let error = answer >= 0 && cpu.is_none();
        #[cfg(CONFIG_LOCKDEP)]
        let error = error || ffi::clock().wrapping_sub(started) > SLOW_NS;
        if error && entry.state.error(ffi::clock()) {
            ffi::warn_disabled(entry.policy);
        }
        if cpu.is_some() {
            return cpu;
        }
    }
    None
}

/// Adds `policy` to the table (`walt_policy_register()`, whose entry checked its name and
/// `select_cpu`): `EEXIST` when it is there already, `EBUSY` when the table is full. Sleeps.
pub(crate) fn register(policy: Registrant) -> Result {
    LOCK.init(c"walt_policy")?;
    let _table = LOCK.write()?;
    if (0..SLOTS).any(|slot| ffi::holds(slot, policy.handle())) {
        return Err(EEXIST);
    }
    let Some(free) = (0..SLOTS).find(|&slot| ffi::empty(slot)) else {
        return Err(EBUSY);
    };
    let first = (0..SLOTS).all(ffi::empty);
    let order = REGISTRATIONS.load(Relaxed).wrapping_add(1);
    REGISTRATIONS.store(order, Relaxed);
    STATE[free].reset(order);
    ffi::publish(free, policy);
    if first {
        POLICIES.enable();
    }
    Ok(())
}

/// Removes `policy` from the table and waits until no CPU is inside it
/// (`walt_policy_unregister()`); nothing for a policy that is not there. Sleeps.
pub(crate) fn unregister(policy: Handle) {
    if LOCK.init(c"walt_policy").is_err() {
        return;
    }
    let Ok(_table) = LOCK.write() else {
        return;
    };
    let Some(slot) = (0..SLOTS).find(|&slot| ffi::holds(slot, policy)) else {
        return;
    };
    ffi::clear(slot);
    rcu::synchronize();
    if (0..SLOTS).all(ffi::empty) {
        POLICIES.disable();
    }
}

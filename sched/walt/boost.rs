// SPDX-License-Identifier: GPL-2.0-only

//! Scheduler boost: while a caller holds a boost type, tasks go to CPUs of higher capacity than
//! their load asks for. Each type counts its callers, and the first type held in priority order
//! is the effective one. Task groups choose the types they take part in.
#![deny(unsafe_code)]

use lunar::{
    prelude::*,
    sync::StaticMutex,
    sysctl::Request, //
};

use crate::core_ctl;
use crate::ffi::boost::{
    self,
    Cgroup,
    Policy,
    BALANCE_BOOST,
    BALANCE_BOOST_DISABLE,
    BOOST_TYPES,
    CONSERVATIVE_BOOST,
    FULL_THROTTLE_BOOST,
    NO_BOOST,
    RESTRAINED_BOOST,
    STORAGE_BOOST, //
};
use crate::ffi::sysctl;

/// The boost data of a task group (C `struct walt_task_group`).
pub(crate) struct Group {
    pub(crate) colocate: bool,
    pub(crate) enable: [bool; BOOST_TYPES],
    pub(crate) kind: Cgroup,
}

impl Group {
    fn new(colocate: bool, conservative: bool, balance: bool, kind: Cgroup) -> Self {
        let mut enable = [false; BOOST_TYPES];
        enable[FULL_THROTTLE_BOOST as usize] = true;
        enable[CONSERVATIVE_BOOST as usize] = conservative;
        enable[STORAGE_BOOST as usize] = true;
        enable[BALANCE_BOOST as usize] = balance;
        Self {
            colocate,
            enable,
            kind,
        }
    }

    /// A group of no particular kind (C `walt_init_tg()`).
    pub(crate) fn other() -> Self {
        Self::new(false, false, false, Cgroup::Other)
    }

    /// The top-app group (C `walt_init_topapp_tg()`).
    pub(crate) fn top_app() -> Self {
        let conservative = boost::soc_feat(boost::CONSERVATIVE_TOPAPP);
        Self::new(true, conservative, true, Cgroup::TopApp)
    }

    /// The foreground group (C `walt_init_foreground_tg()`).
    pub(crate) fn foreground() -> Self {
        let conservative = boost::soc_feat(boost::CONSERVATIVE_FG);
        Self::new(false, conservative, true, Cgroup::Foreground)
    }

    /// The background group (C `walt_init_background_tg()`).
    pub(crate) fn background() -> Self {
        Self::new(false, false, false, Cgroup::Background)
    }
}

/// The callers of each boost type (C `sched_boosts[].refcount`), under the boost mutex (C
/// `boost_mutex`), which also serializes the changes of the effective type, its policy and
/// `sched_boost`.
static BOOSTS: StaticMutex<[i32; BOOST_TYPES]> = StaticMutex::new([0; BOOST_TYPES]);

/// Initializes the boost mutex. WALT's initialization calls it before it enables WALT, from when
/// `sched_set_boost()` takes the mutex, and before it registers `sched_boost`.
pub(crate) fn init() -> Result {
    BOOSTS.init(c"boost_mutex")
}

/// Whether `ty` is a request: a type to enable, the negative of one to disable, or 0 to disable
/// all (C `verify_boost_params()`).
fn valid(ty: i32) -> bool {
    (BALANCE_BOOST_DISABLE..=BALANCE_BOOST as i32).contains(&ty)
}

/// Enters (`on`) or exits boost type `ty` (C `sched_boosts[ty].enter()` and `.exit()`).
fn switch(ty: u32, on: bool) {
    if matches!(ty, FULL_THROTTLE_BOOST | STORAGE_BOOST | BALANCE_BOOST) {
        core_ctl::set_boost(on);
    }
    if matches!(ty, FULL_THROTTLE_BOOST | RESTRAINED_BOOST) {
        boost::frequency_aggregation(on);
    }
}

/// The type of the highest priority that a caller holds, else `NO_BOOST` (C
/// `sched_effective_boost()`).
fn effective(refcounts: &[i32; BOOST_TYPES]) -> u32 {
    // The types are sorted in descending order by priority.
    (FULL_THROTTLE_BOOST..=BALANCE_BOOST)
        .find(|&ty| refcounts[ty as usize] >= 1)
        .unwrap_or(NO_BOOST)
}

/// Drops a caller of type `ty` (C `sched_boost_disable()`).
fn disable(refcounts: &mut [i32; BOOST_TYPES], ty: usize) {
    let prev = boost::boost_type();
    if refcounts[ty] <= 0 {
        return;
    }
    refcounts[ty] = refcounts[ty].wrapping_sub(1);
    if refcounts[ty] != 0 {
        return;
    }
    let next = effective(refcounts);
    if next == prev {
        return;
    }
    // The type has no caller left: exit the effective boost first, then enter the next one.
    switch(prev, false);
    switch(next, true);
}

/// Adds a caller of type `ty` (C `sched_boost_enable()`).
fn enable(refcounts: &mut [i32; BOOST_TYPES], ty: usize) {
    let prev = boost::boost_type();
    refcounts[ty] = refcounts[ty].wrapping_add(1);
    if refcounts[ty] != 1 {
        return;
    }
    // The first caller of the type: if the effective boost changes, exit the previous one and
    // enter the next one.
    let next = effective(refcounts);
    if next == prev {
        return;
    }
    switch(prev, false);
    switch(next, true);
}

/// Drops every caller (C `sched_boost_disable_all()`).
fn disable_all(refcounts: &mut [i32; BOOST_TYPES]) {
    let prev = boost::boost_type();
    if prev != NO_BOOST {
        switch(prev, false);
        for count in &mut refcounts[FULL_THROTTLE_BOOST as usize..=BALANCE_BOOST as usize] {
            *count = 0;
        }
    }
}

/// Sets the policy of boost type `ty` (C `set_boost_policy()`): none for no boost and the
/// restrained one; else the big CPUs where the clusters differ in capacity, otherwise all CPUs.
fn set_policy(ty: u32) {
    let policy = if ty == NO_BOOST || ty == RESTRAINED_BOOST {
        Policy::Off
    } else if boost::hmp_capable() {
        Policy::OnBig
    } else {
        Policy::OnAll
    };
    boost::set_policy(policy);
}

/// Applies the valid request `ty` (C `_sched_set_boost()`).
fn apply(refcounts: &mut [i32; BOOST_TYPES], ty: i32) {
    if ty == 0 {
        disable_all(refcounts);
    } else if ty > 0 {
        enable(refcounts, ty as usize);
    } else {
        disable(refcounts, ty.unsigned_abs() as usize);
    }

    // sched_boost holds the request from user space, which can differ from the effective boost:
    // store the effective one there.
    let current = boost::report(boost::boost_type(), effective(refcounts));
    boost::set_boost_type(current);
    sysctl::sched_boost().set(current);
    set_policy(current);
    boost::trace_set_boost(current as i32);
}

/// Applies request `ty` (C `sched_set_boost()`): `EAGAIN` before WALT is initialized, `EINVAL`
/// for a value out of range.
pub(crate) fn set(ty: i32) -> i32 {
    if boost::disabled() {
        return EAGAIN.to_errno();
    }
    let mut refcounts = match BOOSTS.lock() {
        Ok(refcounts) => refcounts,
        Err(error) => return error.to_errno(),
    };
    if valid(ty) {
        apply(&mut refcounts, ty);
        0
    } else {
        EINVAL.to_errno()
    }
}

/// Enters the default boost, to run its callbacks (C `walt_boost_init()`).
pub(crate) fn start() {
    set(FULL_THROTTLE_BOOST as i32);
}

/// Parses a request to `sched_boost` under the boost mutex and applies a written value. As in
/// the C, a value out of range is refused after it is stored.
pub(crate) fn sched_boost_handler(request: &mut Request<'_>) -> Result {
    let mut refcounts = BOOSTS.lock()?;
    request.parse()?;
    if !request.is_write() {
        return Ok(());
    }
    let ty = sysctl::sched_boost().get() as i32;
    if !valid(ty) {
        return Err(EINVAL);
    }
    apply(&mut refcounts, ty);
    Ok(())
}

#[lunar::export(c_header)]
fn sched_set_boost(r#type: i32) -> i32 {
    set(r#type)
}

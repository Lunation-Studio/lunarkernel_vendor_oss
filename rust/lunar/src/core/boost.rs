// SPDX-License-Identifier: GPL-2.0

//! Boost accounting of the lunar core (`core/boost`).
//!
//! A feature that boosts a task or the whole system reports where the boost takes effect and
//! where it ends; core/boost counts and traces how long each kind holds and how often several
//! hold the same task at once. Reporting changes no decision:
//!
//! ```ignore
//! boost::grant(task, boost::Kind::Vip, prio as u32);   // the task joined a VIP list
//! boost::revoke(task, boost::Kind::Vip);               // it left the list
//! if boost::kinds(task).contains(boost::Kind::Mvp) { /* ... */ }
//!
//! boost::grant_global(boost::Global::GameFloor, khz);  // a system-wide floor applies
//! boost::revoke_global(boost::Global::GameFloor);      // it was cleared
//! ```
//!
//! A source that unloads stops reporting first, then calls [`clear_all`] for its task kinds and
//! [`revoke_global`] for its global ones. Several sources can report the same kind (WALT and a
//! Rust module both put tasks on the MVP list), so there is no claim.
//!
//! The C equivalent is `<lunar/boost.h>`: `lunar_boost_grant()`, `lunar_boost_drop()`,
//! `lunar_boost_kinds()`, `lunar_boost_global_grant()`, `lunar_boost_global_drop()` and
//! `lunar_boost_clear_all()`. The functions of core/boost are not exported, so nothing here that
//! calls them is generic or inline: a module calls these functions, never core/boost.

use crate::{
    bindings,
    task::Task, //
};

/// A per-task boost mechanism (`enum lunar_boost_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// On a WALT MVP list. Reason: the MVP priority; `0x100` when perf_helper promoted it, `0x200`
    /// when the OEM enqueue hook changed the priority that WALT chose.
    Mvp,
    /// On a vip_sched VIP list. Reason: the VIP priority.
    Vip,
    /// RT policy set by os_cpu_qs. Reason: the QS event `<< 8 |` the RT priority.
    Rt,
}

impl Kind {
    fn raw(self) -> bindings::lunar_boost_kind {
        match self {
            Kind::Mvp => bindings::lunar_boost_kind_LUNAR_BOOST_MVP,
            Kind::Vip => bindings::lunar_boost_kind_LUNAR_BOOST_VIP,
            Kind::Rt => bindings::lunar_boost_kind_LUNAR_BOOST_RT,
        }
    }

    fn bit(self) -> u32 {
        1 << self.raw()
    }
}

/// A system-wide boost (`enum lunar_boost_global`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Global {
    /// WALT's effective sched_boost type is not 0. Reason: the type.
    SchedBoost,
    /// A WALT input boost floor applies. Reason: the highest floor in kHz.
    Input,
    /// powersave boost mode with the frequency caps lifted. Reason: 1.
    Powersave,
    /// A mi_game CPU frequency floor applies. Reason: the highest floor in kHz.
    GameFloor,
}

impl Global {
    fn raw(self) -> bindings::lunar_boost_global {
        match self {
            Global::SchedBoost => bindings::lunar_boost_global_LUNAR_BOOST_SCHED_BOOST,
            Global::Input => bindings::lunar_boost_global_LUNAR_BOOST_INPUT,
            Global::Powersave => bindings::lunar_boost_global_LUNAR_BOOST_POWERSAVE,
            Global::GameFloor => bindings::lunar_boost_global_LUNAR_BOOST_GAME_FLOOR,
        }
    }
}

/// The kinds that hold a task, read once by [`kinds`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds(u32);

impl Kinds {
    /// Whether `kind` held the task.
    pub fn contains(self, kind: Kind) -> bool {
        self.0 & kind.bit() != 0
    }

    /// Whether no kind held the task.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Reports that `kind` boosts `task` from now on; granting a held kind again records `reason`.
///
/// Any context.
pub fn grant(task: &Task, kind: Kind, reason: u32) {
    // SAFETY: the task is borrowed, so it is live during the call; the kind is valid.
    unsafe { bindings::lunar_boost_grant(task.as_ptr(), kind.raw(), reason) };
}

/// Reports that `kind` no longer boosts `task`; nothing changes when it did not.
///
/// Any context. The C function is `lunar_boost_drop()`.
pub fn revoke(task: &Task, kind: Kind) {
    // SAFETY: the task is borrowed, so it is live during the call; the kind is valid.
    unsafe { bindings::lunar_boost_drop(task.as_ptr(), kind.raw()) };
}

/// The kinds that hold `task` now.
///
/// Any context.
pub fn kinds(task: &Task) -> Kinds {
    // SAFETY: the task is borrowed, so it is live during the call.
    Kinds(unsafe { bindings::lunar_boost_kinds(task.as_ptr()) })
}

/// Reports that the system-wide boost `g` holds from now on; granting it again records `reason`.
///
/// Any context.
pub fn grant_global(g: Global, reason: u32) {
    // SAFETY: an FFI call with a valid global boost.
    unsafe { bindings::lunar_boost_global_grant(g.raw(), reason) };
}

/// Reports that the system-wide boost `g` no longer holds; nothing changes when it did not.
///
/// Any context.
pub fn revoke_global(g: Global) {
    // SAFETY: an FFI call with a valid global boost.
    unsafe { bindings::lunar_boost_global_drop(g.raw()) };
}

/// Revokes `kind` on every task, once the caller has stopped granting it (when it unloads).
///
/// Process context: it may sleep.
pub fn clear_all(kind: Kind) {
    // SAFETY: the caller is in process context, as documented; the kind is valid.
    unsafe { bindings::lunar_boost_clear_all(kind.raw()) };
}

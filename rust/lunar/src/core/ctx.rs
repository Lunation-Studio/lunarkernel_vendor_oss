// SPDX-License-Identifier: GPL-2.0

//! Task and process context of the lunar core (`core/ctx`).
//!
//! Facts that core/ctx keeps for every task and process, the render-chain hints that features
//! set on threads, and a reference tier derived from them:
//!
//! ```ignore
//! use lunar::core::ctx;
//!
//! let of = ctx::of(task);
//! if of.group() == ctx::Group::TopApp && of.render() { /* ... */ }
//! if of.tier() == ctx::Tier::Critical { /* ... */ }
//!
//! let proc = ctx::proc(task);
//! if let Some(left) = proc.top_leave_ms() {
//!     let ago = ctx::now_ms().wrapping_sub(left);
//! }
//! ```
//!
//! The visible processes (top-app and foreground_window), least recently changed first:
//!
//! ```ignore
//! for v in ctx::visible().iter() {
//!     if v.window { /* a freeform window that is not top-app */ }
//! }
//! ```
//!
//! A feature that knows which threads are on the render chain sets a hint on them through a
//! [`HintSource`] in a static:
//!
//! ```ignore
//! static SCENE_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::Scene);
//!
//! let claim = SCENE_HINT.claim()?;      // init; kept in the module struct
//! SCENE_HINT.set(&task, true);          // write path
//! let on = ctx::of(&task).hint(ctx::Hint::Scene);
//! drop(claim);                          // unload: clears every thread
//! ```
//!
//! The C equivalent is `<lunar/ctx.h>`: `lunar_ctx_group()`, `lunar_ctx_render()`,
//! `lunar_ctx_tier()`, `lunar_ctx_proc()`, `lunar_ctx_frozen()`, `lunar_ctx_now_ms()`,
//! `lunar_ctx_visible()`, `lunar_ctx_hints()`, `lunar_ctx_hint_claim()`, `lunar_ctx_hint_set()`
//! and `lunar_ctx_hint_release()`. core/ctx keeps which source holds each hint; a [`HintSource`] only
//! passes its own address as the owner.
//!
//! Every read works in any context. Times are boot time in ms (suspend included) truncated to
//! `u32`, so compare them with wrapping subtraction. The functions of core/ctx are not exported,
//! so nothing here is generic or inline: a module calls these functions, never core/ctx.

use crate::{
    bindings,
    error::to_result,
    ffi::c_void,
    prelude::*,
    task::Task, //
};
use core::{
    ptr,
    sync::atomic::AtomicU8, //
};

/// How long after leaving top-app a process counts as [`Tier::Recent`], in seconds.
pub const RECENT_DEFAULT_S: u32 = 300;

/// How many visible processes core/ctx keeps (`LUNAR_CTX_VISIBLE_MAX`).
pub const VISIBLE_MAX: usize = bindings::LUNAR_CTX_VISIBLE_MAX as usize;

/// The cpuset group of a thread or process (`enum lunar_ctx_group`).
///
/// More groups may follow, so match it with a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Group {
    /// Never written: the task has not been created or migrated since core/ctx started.
    Unknown,
    /// `top-app`.
    TopApp,
    /// `foreground`.
    Foreground,
    /// `background`.
    Background,
    /// `system-background`.
    SystemBackground,
    /// `restricted`.
    Restricted,
    /// Any other cpuset, the root included.
    Other,
    /// `foreground_window`: a visible freeform window that is not top-app (Android 16).
    ForegroundWindow,
}

impl Group {
    fn from_raw(raw: u32) -> Self {
        match raw {
            1 => Group::TopApp,
            2 => Group::Foreground,
            3 => Group::Background,
            4 => Group::SystemBackground,
            5 => Group::Restricted,
            6 => Group::Other,
            7 => Group::ForegroundWindow,
            _ => Group::Unknown,
        }
    }
}

/// The reference tier of a task (`enum lunar_ctx_tier`); see the README of core/ctx.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The main thread, a RenderThread or a thread with a [`Hint`] of the top-app process, or
    /// surfaceflinger.
    Critical,
    /// A thread in the top-app, foreground or foreground_window cpuset.
    Foreground,
    /// A process that left top-app within [`RECENT_DEFAULT_S`]; one that left because the display
    /// went off stays recent while it is off and for [`RECENT_DEFAULT_S`] after it goes on.
    Recent,
    /// Another unfrozen app process.
    Background,
    /// A process frozen by the cgroup v2 freezer.
    Frozen,
    /// Kernel threads and system processes.
    System,
}

impl Tier {
    fn from_raw(raw: u32) -> Self {
        match raw {
            0 => Tier::Critical,
            1 => Tier::Foreground,
            2 => Tier::Recent,
            3 => Tier::Background,
            4 => Tier::Frozen,
            _ => Tier::System,
        }
    }
}

/// The context of one task.
pub struct TaskCtx<'a>(&'a Task);

impl TaskCtx<'_> {
    /// The cpuset group of the thread.
    pub fn group(&self) -> Group {
        // SAFETY: the task is borrowed, so it is live during the call.
        Group::from_raw(unsafe { bindings::lunar_ctx_group(self.0.as_ptr()) })
    }

    /// Whether the thread is named RenderThread or has any [`Hint`].
    pub fn render(&self) -> bool {
        // SAFETY: the task is borrowed, so it is live during the call.
        unsafe { bindings::lunar_ctx_render(self.0.as_ptr()) }
    }

    /// The reference tier of the thread.
    pub fn tier(&self) -> Tier {
        // SAFETY: the task is borrowed, so it is live during the call.
        Tier::from_raw(unsafe { bindings::lunar_ctx_tier(self.0.as_ptr()) })
    }

    /// Whether `hint` is on for the thread.
    pub fn hint(&self, hint: Hint) -> bool {
        // SAFETY: the task is borrowed, so it is live during the call.
        let hints = unsafe { bindings::lunar_ctx_hints(self.0.as_ptr()) };
        hints & hint.bit() != 0
    }
}

/// The context of `task`.
pub fn of(task: &Task) -> TaskCtx<'_> {
    TaskCtx(task)
}

/// A consistent copy of the context of a process; [`ProcCtx::frozen`] reads the live state.
pub struct ProcCtx<'a> {
    raw: bindings::lunar_ctx_proc,
    task: &'a Task,
}

impl ProcCtx<'_> {
    /// The cpuset group of the process; `Unknown` also when no consistent copy was read.
    pub fn group(&self) -> Group {
        Group::from_raw(self.raw.group)
    }

    /// When the process last entered top-app by migration.
    pub fn top_enter_ms(&self) -> Option<u32> {
        (self.raw.top_enter_ms != 0).then_some(self.raw.top_enter_ms)
    }

    /// When the process last left top-app, after having entered it.
    pub fn top_leave_ms(&self) -> Option<u32> {
        (self.raw.top_leave_ms != 0).then_some(self.raw.top_leave_ms)
    }

    /// When the cgroup v2 freezer reported the process frozen; `None` unless it is frozen now.
    pub fn frozen_since_ms(&self) -> Option<u32> {
        (self.raw.frozen_ms != 0).then_some(self.raw.frozen_ms)
    }

    /// Whether the process's cgroup is frozen or freezing now; system sleep does not count.
    pub fn frozen(&self) -> bool {
        // SAFETY: the task is borrowed, so it is live during the call.
        unsafe { bindings::lunar_ctx_frozen(self.task.as_ptr()) }
    }
}

/// The context of `task`'s process.
pub fn proc(task: &Task) -> ProcCtx<'_> {
    let mut raw = bindings::lunar_ctx_proc {
        group: 0,
        top_enter_ms: 0,
        top_leave_ms: 0,
        frozen_ms: 0,
    };
    // SAFETY: the task is borrowed, so it is live; `raw` is exclusively borrowed for the call.
    unsafe { bindings::lunar_ctx_proc(task.as_ptr(), &mut raw) };
    ProcCtx { raw, task }
}

/// The clock of core/ctx: boot time in ms, never 0.
pub fn now_ms() -> u32 {
    // SAFETY: an FFI call with no requirements.
    unsafe { bindings::lunar_ctx_now_ms() }
}

/// A visible process (`struct lunar_ctx_visible`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleEntry {
    /// Its thread group.
    pub tgid: i32,
    /// Its uid.
    pub uid: u32,
    /// Its process group is top-app.
    pub top: bool,
    /// Its process group is foreground_window.
    pub window: bool,
    /// The display it is on; `None` until a provider can tell.
    pub display: Option<u8>,
    /// When it became visible; moving between top-app and foreground_window keeps it.
    pub since_ms: u32,
}

/// A copy of the visible processes, least recently changed first.
pub struct Visible {
    raw: [bindings::lunar_ctx_visible; VISIBLE_MAX],
    len: usize,
}

impl Visible {
    /// The number of visible processes.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no process is visible.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The visible processes, least recently changed first.
    pub fn iter(&self) -> impl Iterator<Item = VisibleEntry> + '_ {
        self.raw[..self.len].iter().map(|v| VisibleEntry {
            tgid: v.tgid,
            uid: v.uid,
            top: u32::from(v.flags) & bindings::LUNAR_CTX_VISIBLE_TOP != 0,
            window: u32::from(v.flags) & bindings::LUNAR_CTX_VISIBLE_WINDOW != 0,
            display: (u32::from(v.display) != bindings::LUNAR_CTX_DISPLAY_UNKNOWN)
                .then_some(v.display),
            since_ms: v.since_ms,
        })
    }
}

/// The visible processes now. Any context but NMI, scheduler hooks included.
pub fn visible() -> Visible {
    let mut out = Visible {
        raw: [const {
            bindings::lunar_ctx_visible {
                tgid: 0,
                uid: 0,
                since_ms: 0,
                flags: 0,
                display: 0,
            }
        }; VISIBLE_MAX],
        len: 0,
    };
    // SAFETY: `out.raw` is exclusively borrowed and holds `VISIBLE_MAX` entries, the count passed.
    let n = unsafe { bindings::lunar_ctx_visible(out.raw.as_mut_ptr(), VISIBLE_MAX as i32) };
    out.len = (n.max(0) as usize).min(VISIBLE_MAX);
    out
}

/// A render-chain hint (`enum lunar_ctx_hint`); one bit per hint, one source per hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Hint {
    /// On the scene list that user space writes.
    Scene,
    /// A key task of the performance HAL that produces frames.
    KeyTask,
    /// A render thread of the game that the game scheduler drives.
    Game,
}

impl Hint {
    fn raw(self) -> bindings::lunar_ctx_hint {
        match self {
            Hint::Scene => bindings::lunar_ctx_hint_LUNAR_CTX_HINT_SCENE,
            Hint::KeyTask => bindings::lunar_ctx_hint_LUNAR_CTX_HINT_KEYTASK,
            Hint::Game => bindings::lunar_ctx_hint_LUNAR_CTX_HINT_GAME,
        }
    }

    fn bit(self) -> u32 {
        1 << self.raw()
    }
}

/// The source of one hint, kept in a static.
///
/// core/ctx lets one source of a hint hold its claim at a time and identifies the source by the
/// address of this static, so [`HintSource::set`] does nothing while this source holds none.
pub struct HintSource {
    hint: Hint,
    /// Never read or written. Interior mutability keeps a `const` source from being promoted to a
    /// `'static` reference, whose address need not be unique, so [`HintSource::claim`] takes
    /// only a real static (or leaked memory).
    _static_only: AtomicU8,
}

impl HintSource {
    /// A source of `hint`.
    pub const fn new(hint: Hint) -> Self {
        HintSource {
            hint,
            _static_only: AtomicU8::new(0),
        }
    }

    /// The owner that core/ctx records for this source: its address.
    fn owner(&self) -> *const c_void {
        ptr::from_ref(self).cast()
    }

    /// Takes the claim of the hint; `EBUSY` while any source of the hint holds it.
    ///
    /// Process context.
    pub fn claim(&'static self) -> Result<HintClaim> {
        // SAFETY: an FFI call; the hint is valid. The owner is the address of this source, which
        // `&'static self` keeps valid while it holds the claim; the source cannot be a promoted
        // `const` (see `_static_only`), so no other source has the same address.
        to_result(unsafe { bindings::lunar_ctx_hint_claim(self.hint.raw(), self.owner()) })?;
        Ok(HintClaim { source: self })
    }

    /// Turns the hint on or off on `task`; does nothing while this source holds no claim.
    ///
    /// Any context. Changes only the bit of this hint.
    pub fn set(&self, task: &Task, on: bool) {
        // SAFETY: the task is borrowed, so it is live during the call; the hint is valid. core/ctx
        // changes the bit only while this source holds the claim.
        unsafe { bindings::lunar_ctx_hint_set(task.as_ptr(), self.hint.raw(), self.owner(), on) };
    }
}

/// The claim of a hint, kept in the module's state.
///
/// Dropping it makes [`HintSource::set`] of its source do nothing, then clears the hint on every
/// thread and releases the claim. Process context: the drop may sleep.
#[must_use]
pub struct HintClaim {
    source: &'static HintSource,
}

impl Drop for HintClaim {
    fn drop(&mut self) {
        let source = self.source;
        // SAFETY: process context, as the type documents; the hint is valid and this source holds
        // its claim. It waits for the setters that still saw the claim held.
        unsafe { bindings::lunar_ctx_hint_release(source.hint.raw(), source.owner()) };
    }
}

// SPDX-License-Identifier: GPL-2.0
//! The OEM callback set, its publication and SRCU read side, and the C entry points.
#![allow(unsafe_code)]

use core::cell::UnsafeCell;

use core::ptr;

use core::sync::atomic::{
    AtomicI64,
    Ordering, //
};

use lunar::ffi::{
    c_int,
    c_void, //
};

use lunar::{
    binder::{
        Proc,
        ProcList, //
    },
    bindings,
    prelude::*,
    task::Task, //
};

use crate::common::ffi::*;

use crate::common::ffi::binder_bindings::{
    bg_call_query,
    bg_call_send,
    bg_call_trans,
    bg_callbacks, //
};

const EMPTY: State = State {
    set: Oem::zero(),
    list: None,
};

#[derive(Clone, Copy)]
struct State {
    set: Oem,
    list: Option<ProcList>,
}

struct Shared(UnsafeCell<State>);

// SAFETY: STATE is accessed only while holding its IRQ-safe publication lock.
unsafe impl Sync for Shared {}

/// A callback of the OEM set.
#[derive(Clone, Copy)]
pub(crate) enum Event {
    /// An async allocation left too little space.
    Overflow,
    /// A reply.
    Reply,
    /// A new transaction.
    Transaction,
    /// A thread waits for work.
    Wait,
    /// The busy query of a UID.
    Query,
}

/// The callback set and the process list, read once under the SRCU read lock of the callbacks.
///
/// The read lock keeps every callback of the snapshot loaded until the reader is dropped.
pub(crate) struct Reader {
    state: State,
    _read: SrcuRead,
}

impl Reader {
    /// The process list of the first complete preset.
    pub(crate) fn list(&self) -> Option<ProcList> {
        self.state.list
    }

    /// The overflow factor of the set.
    pub(crate) fn threshold(&self) -> u64 {
        self.state.set.threshold
    }

    /// The overflow floor of the set.
    pub(crate) fn space(&self) -> u64 {
        self.state.set.space
    }

    fn callback(&self, event: Event) -> *mut c_void {
        let set = &self.state.set;
        match event {
            Event::Overflow => set.overflow,
            Event::Reply => set.reply,
            Event::Transaction => set.transaction,
            Event::Wait => set.wait,
            Event::Query => set.query,
        }
    }

    /// Whether the set has a callback for `event`.
    pub(crate) fn has(&self, event: Event) -> bool {
        !self.callback(event).is_null()
    }

    /// Calls the overflow, reply or wait callback, if it is set.
    pub(crate) fn send(
        &self,
        event: Event,
        dst: &Task,
        src: Option<&Task>,
        tid: i32,
        oneway: bool,
        code: i32,
    ) {
        let callback = match event {
            Event::Overflow | Event::Reply | Event::Wait => self.callback(event),
            Event::Transaction | Event::Query => return,
        };
        if callback.is_null() {
            return;
        }
        // SAFETY: these three slots hold millet_oem_send callbacks, which the SRCU read lock
        // keeps loaded; the borrowed tasks stay live for the call.
        unsafe {
            bg_call_send(
                core::mem::transmute::<*mut c_void, _>(callback),
                dst.as_ptr().cast(),
                task_ptr(src).cast(),
                tid,
                oneway,
                code,
            )
        };
    }

    /// Calls the transaction callback, if it is set. It may call
    /// `millet_reset_isfrozen_pinned()` with `target`.
    pub(crate) fn transaction(
        &self,
        dst: &Task,
        src: Option<&Task>,
        tid: i32,
        oneway: bool,
        code: i32,
        target: &Proc,
    ) {
        let callback = self.callback(Event::Transaction);
        if callback.is_null() {
            return;
        }
        // SAFETY: the slot holds a millet_oem_trans callback, which the SRCU read lock keeps
        // loaded; the borrowed tasks and target stay live for the call.
        unsafe {
            bg_call_trans(
                core::mem::transmute::<*mut c_void, _>(callback),
                dst.as_ptr().cast(),
                task_ptr(src).cast(),
                tid,
                oneway,
                code,
                target.as_ptr().cast(),
            )
        };
    }

    /// Calls the query callback, if it is set.
    pub(crate) fn query(&self, uid: i32, task: &Task, tid: i32, pid: i32, busy: bool) {
        let callback = self.callback(Event::Query);
        if callback.is_null() {
            return;
        }
        // SAFETY: the slot holds a millet_oem_query callback, which the SRCU read lock keeps
        // loaded; the borrowed task stays live for the call.
        unsafe {
            bg_call_query(
                core::mem::transmute::<*mut c_void, _>(callback),
                uid,
                task.as_ptr().cast(),
                tid,
                pid,
                busy as i32,
            )
        };
    }
}

static STATE_LOCK: IrqLock = IrqLock::new();

static LAST_ASYNC_WARNING: AtomicI64 = AtomicI64::new(0);

static STATE: Shared = Shared(UnsafeCell::new(EMPTY));

lunar::static_srcu!(bg_callbacks);

/// Takes the read lock of the callbacks, then reads the published state.
pub(crate) fn read() -> Reader {
    // SAFETY: C initializes this persistent domain before any hook can be registered.
    let read = unsafe { SrcuRead::lock(ptr::addr_of_mut!(bg_callbacks)) };
    let flags = STATE_LOCK.lock();
    // SAFETY: the IRQ-safe publication guard serializes access to the initialized state.
    let state = unsafe { *STATE.0.get() };
    drop(flags);
    Reader { state, _read: read }
}

fn task_ptr(task: Option<&Task>) -> *mut bindings::task_struct {
    task.map_or(ptr::null_mut(), Task::as_ptr)
}

/// Keeps the first process list that a preset passes; later ones change nothing.
pub(crate) fn keep(list: Option<ProcList>) {
    let flags = STATE_LOCK.lock();
    // SAFETY: the publication lock excludes every other access to the initialized STATE.
    let state = unsafe { &mut *STATE.0.get() };
    // Safety deviation: a preset without the list does not seal the state.
    if state.list.is_none() {
        state.list = list;
    }
    drop(flags);
}

/// Forgets the callbacks and the list, then waits for every reader to finish. Not under the
/// publication lock or a read lock.
pub(crate) fn clear() {
    let flags = STATE_LOCK.lock();
    // SAFETY: the lock excludes all other accesses to this state, even during teardown.
    unsafe { *STATE.0.get() = EMPTY };
    drop(flags);
    drain();
}

fn drain() {
    // SAFETY: no publication lock or read-side guard is held during this module's removal.
    unsafe { bindings::synchronize_srcu(ptr::addr_of_mut!(bg_callbacks)) };
}

/// Copies `output.len()` bytes of the request from user space.
pub(crate) fn copy_request(address: usize, output: &mut [u8]) -> bool {
    let dest = output.as_mut_ptr().cast();
    let src = address as *const c_void;
    let len = output.len();
    let atomic = lunar::task::preempt_count() != 0 || lunar::task::irqs_disabled();
    // SAFETY: output is writable for len bytes. Both copies validate the user address,
    // and the nofault variant is used whenever the caller cannot sleep.
    unsafe {
        if atomic {
            bindings::copy_from_user_nofault(dest, src, len) == 0
        } else {
            lunar::bindings::_copy_from_user(dest, src, len as _) == 0
        }
    }
}

/// Logs a one-way call to a frozen app, in stock's printk format.
pub(crate) fn debug_log(src: &Task, dst: &Task, code: i32, desc: &[u8; 140]) {
    let src = src.as_ptr().cast();
    let dst = dst.as_ptr().cast();
    // SAFETY: both borrowed tasks stay live until printk returns; desc ends with a NUL (its
    // last byte is never written).
    unsafe {
        bindings::_printk(c"\x013millet_kernel calleruid:%d callerPid:%d targetUid:%d targetPid:%d  code:%d  desc:%s".as_ptr().cast(),
            uid(src) as i32, tgid(src), uid(dst) as i32, tgid(dst), code, desc.as_ptr());
    }
}

/// Whether five seconds passed since the last low async space warning; claims the slot.
pub(crate) fn async_warning_due() -> bool {
    // SAFETY: the monotonic clock may be read in the allocator hook's context.
    let now = unsafe { bindings::ktime_get() };
    LAST_ASYNC_WARNING
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            (now.saturating_sub(last) >= 5_000_000_000).then_some(now)
        })
        .is_ok()
}

#[lunar::export(c_header)]
unsafe fn oem_register_binder_hook(set: *mut Oem) {
    if set.is_null() {
        return;
    }
    let _guard = STATE_LOCK.lock();
    // One publication unit, rather than stock's torn seven-word update.
    // SAFETY: the export caller lends its initialized callback set; the state guard serializes the copy.
    unsafe {
        (*STATE.0.get()).set = *set;
    }
}

#[lunar::export(c_header)]
unsafe fn oem_unregister_binder_hook(set: *const Oem) {
    let flags = STATE_LOCK.lock();
    // SAFETY: the IRQ-safe publication guard serializes access to the initialized Binder state.
    let old = unsafe { (*STATE.0.get()).set };
    if !set.is_null() {
        // SAFETY: the C caller lends its initialized callback set; all publication mutations hold the state guard.
        let set = unsafe { &*set };
        if old.overflow == set.overflow
            && old.reply == set.reply
            && old.transaction == set.transaction
            && old.wait == set.wait
            && old.query == set.query
        {
            // SAFETY: the IRQ-safe publication guard serializes access to the initialized Binder state.
            unsafe { (*STATE.0.get()).set = Oem::zero() };
        }
    }
    drop(flags);
    drain();
}

/// Borrows the process that a C caller passes.
///
/// # Safety
/// A non-null `proc` is a live binder_proc that stays allocated for `'a`.
unsafe fn borrow_proc<'a>(proc: *mut c_void) -> Option<&'a Proc> {
    // SAFETY: the caller guarantees a live process for 'a.
    (!proc.is_null()).then(|| unsafe { Proc::from_raw(proc.cast()) })
}

unsafe fn reset_isfrozen_rust(srcuid: u32, pid: c_int, found: c_int, target: *mut c_void) -> c_int {
    let callbacks = read();
    let Some(list) = callbacks.list() else {
        return 0;
    };
    let count = lunar::task::preempt_count();
    if count & 0x00ff_ff00 != 0 {
        pr_err!("millet reset_isfrozen in_interrupt pid={}\n", pid);
        return 0;
    }
    let irq = lunar::task::preempt_count() & 0x000f_0000;
    let soft = lunar::task::preempt_count() & 0x0000_ff00;
    if irq != 0 || soft != 0 {
        pr_err!(
            "millet reset_isfrozen irq={} soft={} pid={}\n",
            irq,
            soft,
            pid
        );
        return 0;
    }
    let count = lunar::task::preempt_count() as i32;
    if count >= 1 {
        pr_err!(
            "millet reset_isfrozen preempt_count={} pid={}\n",
            count,
            pid
        );
        return 0;
    }
    // Safety deviations: NULL target and IRQ-off paths cannot sleep safely.
    // SAFETY: the export caller keeps a non-null target allocated through this call.
    let Some(target) = (unsafe { borrow_proc(target) }) else {
        return 0;
    };
    if lunar::task::irqs_disabled() {
        return 0;
    }
    // A sleepable caller, as checked above.
    let procs = list.lock();
    let result = crate::binder::reset_target(srcuid, found, target);
    drop(procs);
    result
}

/// Internal transaction callback API. The r73 caller holds target.tmp_ref
/// across android_vh_binder_trans and calls it without either inner_lock.
/// That pin replaces the lifetime protection from the global Binder mutex:
/// no list is traversed, and only the inner-lock-protected byte is changed.
#[lunar::export(c_header)]
unsafe fn millet_reset_isfrozen_pinned(
    srcuid: u32,
    pid: c_int,
    found: c_int,
    target: *mut c_void,
) -> c_int {
    // Stock only hides one count, namely the tracepoint's own preempt disable.
    // Preserve its guards/logging if a caller has any additional atomic state.
    if lunar::task::preempt_count() != 1 {
        // SAFETY: this passes through the original target lifetime and lock preconditions.
        return unsafe { reset_isfrozen_rust(srcuid, pid, found, target) };
    }
    let callbacks = read();
    if callbacks.list().is_none() || lunar::task::irqs_disabled() {
        return 0;
    }
    // SAFETY: the export caller keeps a non-null target allocated through this call.
    let Some(target) = (unsafe { borrow_proc(target) }) else {
        return 0;
    };
    crate::binder::reset_target(srcuid, found, target)
}

#[lunar::export(c_header)]
fn query_binder_app_stat(uid: c_int) {
    crate::binder::query(uid);
}

#[lunar::export(c_header)]
unsafe fn reset_isfrozen(uid: i32, pid: i32, found: i32, proc: *mut c_void) -> i32 {
    // SAFETY: the C export caller retains the target and enters without either Binder inner lock.
    unsafe { reset_isfrozen_rust(uid as u32, pid, found, proc) }
}

lunar::indirect_call! {
    bg_call_send {
        glue: true,
        targets: [
            mb_overflow,
            mb_reply,
            mb_wait,
        ],
    },
    bg_call_trans {
        glue: true,
        targets: [
            mb_transaction,
        ],
    },
    bg_call_query {
        glue: true,
        targets: [
            mb_query,
        ],
    },
}

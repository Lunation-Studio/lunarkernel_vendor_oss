// SPDX-License-Identifier: GPL-2.0
//! The five Binder hooks and the busy and reset walks, on the views of `lunar::binder`.

use lunar::{
    binder::{
        Alloc,
        Proc,
        ProcList,
        ProcLocked,
        Thread,
        ThreadLocked,
        TransactionData,
        Works, //
    },
    prelude::*,
    task::{
        current,
        Task, //
    },
    vendor_hook::Registration, //
};

use crate::{
    common::ffi::{
        debug_value,
        STOCK_OS3, //
    },
    ffi::{
        self,
        Event, //
    }, //
};

/// The data of the hook registrations.
pub(crate) struct Hook;

/// The five hook registrations; dropping them detaches the preset hook first.
pub(crate) struct Registrations {
    preset: Option<Registration<binder_preset::Hook>>,
    wait: Option<Registration<binder_wait_for_work::Hook>>,
    transaction: Option<Registration<binder_trans::Hook>>,
    reply: Option<Registration<binder_reply::Hook>>,
    alloc: Option<Registration<binder_alloc_new_buf_locked::Hook>>,
}

impl Registrations {
    pub(crate) fn new() -> Result<Self> {
        let alloc = binder_alloc_new_buf_locked::register(&HOOK)?;
        let reply = binder_reply::register(&HOOK)?;
        let transaction = binder_trans::register(&HOOK)?;
        let wait = binder_wait_for_work::register(&HOOK)?;
        let preset = binder_preset::register(&HOOK)?;
        Ok(Self {
            preset: Some(preset),
            wait: Some(wait),
            transaction: Some(transaction),
            reply: Some(reply),
            alloc: Some(alloc),
        })
    }
}

impl Drop for Registrations {
    fn drop(&mut self) {
        self.preset.take();
        self.wait.take();
        self.transaction.take();
        self.reply.take();
        self.alloc.take();
        ffi::clear();
    }
}

static HOOK: Hook = Hook;

/// The UID of the task's real credentials, in the initial user namespace.
fn uid(task: &Task) -> u32 {
    task.uid().into_raw().val
}

/// Keeps the first process list that binder_open() passes.
#[lunar::hook(android_vh_binder_preset)]
fn binder_preset(_: &Hook, list: Option<ProcList>, _: &Proc) {
    ffi::keep(list);
}

/// Reports a one-way allocation that leaves too little async space. Wrapping u64 threshold
/// arithmetic, as stock; never sets `fail`.
#[lunar::hook(android_vh_binder_alloc_new_buf_locked)]
fn binder_alloc_new_buf_locked(
    _: &Hook,
    size: usize,
    alloc: &Alloc,
    target: Option<&Proc>,
    _: &mut bool,
) {
    let Some(target) = target else {
        return;
    };
    let free = alloc.free_async_space();
    let warn = STOCK_OS3 && free <= size.wrapping_add(0x10000) && ffi::async_warning_due();
    let callbacks = ffi::read();
    let report = callbacks.has(Event::Overflow)
        && ((free as u64)
            < callbacks
                .threshold()
                .wrapping_mul((size as u64).wrapping_add(104))
            || (free as u64) < callbacks.space());
    if !warn && !report {
        return;
    }
    let owner = target.task();
    let caller = current();
    if warn {
        pr_info!(
            "MIUI async transaction from {:5}:{:5} to {:5}:0 apply:{} free:{}, may fail!\n",
            caller.tgid(),
            caller.pid(),
            alloc.pid(),
            size,
            free
        );
    }
    if let (true, Some(owner)) = (report, owner) {
        callbacks.send(
            Event::Overflow,
            owner,
            Some(&*caller),
            caller.pid(),
            false,
            0,
        );
    }
}

/// Stock mi_binder_replay, including its original UID partition downstream.
#[lunar::hook(android_vh_binder_reply)]
fn binder_reply(_: &Hook, target: &Proc, proc: &Proc, thread: &Thread, request: &TransactionData) {
    let callbacks = ffi::read();
    if !callbacks.has(Event::Reply) {
        return;
    }
    if let Some(dst) = target.task() {
        callbacks.send(
            Event::Reply,
            dst,
            proc.task(),
            thread.pid(),
            request.oneway(),
            request.code() as i32,
        );
    }
}

/// Six-argument transaction callback; retain tracepoint preemption state.
#[lunar::hook(android_vh_binder_trans)]
fn binder_trans(_: &Hook, target: &Proc, proc: &Proc, thread: &Thread, request: &TransactionData) {
    let callbacks = ffi::read();
    let dst = target.task();
    if let (true, Some(dst)) = (callbacks.has(Event::Transaction), dst) {
        // Safety deviation: never manually lower preempt_count. The pinned reset API that the
        // callback may call takes target's inner lock without the sleeping list mutex, relying
        // on the temporary reference to target that this hook's caller holds.
        callbacks.transaction(
            dst,
            proc.task(),
            thread.pid(),
            request.oneway(),
            request.code() as i32,
            target,
        );
    }
    transaction_debug(dst, proc, request);
}

fn transaction_debug(dst: Option<&Task>, proc: &Proc, request: &TransactionData) {
    let Some(dst) = dst else {
        return;
    };
    if debug_value() == 0
        || !request.oneway()
        || uid(dst) <= 10000
        || !lunar::task::freezer_state(dst)
    {
        return;
    }
    let Some(src) = proc.task() else {
        return;
    };
    let mut raw = [0u8; 140];
    let mut desc = [0u8; 140];
    let n = request.size().min(140);
    if !ffi::copy_request(request.buffer(), &mut raw[..n]) {
        return;
    }
    let mut i = 0;
    if n >= 18 {
        while i < 62 && 17 + 2 * i < n && raw[16 + 2 * i] != 0 {
            desc[i] = raw[16 + 2 * i];
            i += 1;
        }
    }
    ffi::debug_log(src, dst, request.code() as i32, &desc);
}

/// A thread that waits for work while the transaction on top of its stack is out: tell the OEM
/// callback whom it waits on. The caller holds proc's inner lock.
#[lunar::hook(android_vh_binder_wait_for_work)]
fn binder_wait_for_work(_: &Hook, _: bool, thread: &Thread, proc: &ProcLocked) {
    let callbacks = ffi::read();
    if !callbacks.has(Event::Wait) {
        return;
    }
    // binder_wait_for_work() already holds the inner lock; locking it again would deadlock.
    let Some(thread) = proc.thread(thread) else {
        return;
    };
    let Some(stack) = thread.stack() else {
        return;
    };
    let (dst, flags, code) = {
        let t = stack.lock();
        let dst = t.to_proc().and_then(Proc::task).and_then(Task::try_get);
        (dst, t.flags(), t.code())
    };
    if let Some(dst) = dst {
        callbacks.send(
            Event::Wait,
            &dst,
            proc.task(),
            thread.pid(),
            flags & 1 != 0,
            code as i32,
        );
    }
}

/// Clears a frozen target, as stock reset_isfrozen(). The caller keeps `target` allocated and
/// does not hold its inner lock.
pub(crate) fn reset_target(srcuid: u32, found: i32, target: &Proc) -> i32 {
    let target = target.lock();
    if target.task().is_none() {
        0
    } else if !target.frozen() {
        2
    } else if found == 0 {
        0
    } else {
        target.thaw();
        pr_err!(
            "millet reset_isfrozen sruid={} pid={}:\n",
            srcuid as i32,
            target.pid()
        );
        1
    }
}

/// Whether a work list holds a transaction that waits for a reply. The carry crosses all todo
/// work and all threads of one process, as stock: a transaction to `thread` (to no thread for
/// the process list) sets it, and it stops the walk once it is 1.
fn work_busy(works: Works<'_>, thread: Option<&ThreadLocked>, carry: &mut i32) -> bool {
    for work in works {
        let Some(t) = work.transaction() else {
            continue;
        };
        {
            let t = t.lock();
            let target = match (t.to_thread(), thread) {
                (None, None) => true,
                (Some(to), Some(thread)) => to == thread,
                _ => false,
            };
            if target {
                *carry = t.need_reply() as i32;
            }
        }
        if *carry == 1 {
            return true;
        }
    }
    false
}

/// Whether the process has pending work or a thread that serves a transaction.
fn proc_busy(proc: &Proc, modern: bool) -> bool {
    if proc.task().is_none() {
        return false;
    }
    let proc = proc.lock();
    let mut carry = -1;
    let mut busy = false;
    if proc.task().is_some() {
        busy = if modern {
            work_busy(proc.todo(), None, &mut carry)
        } else {
            proc.todo().next().is_some()
        };
    }
    // Stock skips a thread whose task is NULL. Binder sets thread->task before it links the
    // thread into the tree and never clears it there, so every listed thread has one.
    for thread in proc.threads() {
        if busy {
            break;
        }
        busy = if modern {
            work_busy(thread.todo(), Some(thread), &mut carry)
        } else {
            thread.todo().next().is_some()
        };
        if busy {
            break;
        }
        let Some(stack) = thread.stack() else {
            continue;
        };
        let t = stack.lock();
        if t.to_thread().is_some_and(|to| to == thread) {
            if modern {
                carry = t.need_reply() as i32;
                busy = carry == 1;
            } else {
                busy = true;
            }
        }
    }
    busy
}

/// Reports whether any process of `uid` is busy in Binder. Process context only.
pub(crate) fn query(uid_value: i32) {
    let callbacks = ffi::read();
    let Some(list) = callbacks.list() else {
        return;
    };
    if !callbacks.has(Event::Query) {
        return;
    }
    // Netlink calls this in process context. Do not sleep for a bad external caller in atomic
    // context (the stock API has no such guard).
    if lunar::task::preempt_count() != 0 || lunar::task::irqs_disabled() {
        return;
    }
    let procs = list.lock();
    let mut busy = false;
    for proc in procs.iter() {
        // Do not stop after a busy process. The per-process switch is read again each time,
        // including the exact byte == 1 condition.
        if proc
            .task()
            .is_some_and(|task| uid(task) == uid_value as u32)
            && proc_busy(proc, crate::common::ffi::binder_switch() == 1)
        {
            busy = true;
        }
    }
    let me = current();
    // One callback for the whole call, kept by the SRCU read lock; the list mutex stays held.
    callbacks.query(uid_value, &me, 0, me.pid(), busy);
    drop(procs);
}

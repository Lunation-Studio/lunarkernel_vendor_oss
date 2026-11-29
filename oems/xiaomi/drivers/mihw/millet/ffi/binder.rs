// SPDX-License-Identifier: GPL-2.0
//! Binder vendor-hook contracts, callback publication, and C entry points.
#![allow(unsafe_code)]

#[path = "binder_private.rs"]
mod private;

use crate::ffi::*;
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{
    AtomicI64,
    Ordering, //
};
use kernel::c_str;
use lunar::ffi::{
    c_int,
    c_void, //
};
use lunar::{
    bindings,
    prelude::*,
    vendor_hook::Registration, //
};
use private::*;

extern "C" {
    static mut bg_callbacks: u8;
    fn bg_call_send(
        callback: *mut c_void,
        dst: *mut Task,
        src: *mut Task,
        tid: i32,
        oneway: bool,
        code: i32,
    );
    fn bg_call_trans(
        callback: *mut c_void,
        dst: *mut Task,
        src: *mut Task,
        tid: i32,
        oneway: bool,
        code: i32,
        target: *mut c_void,
    );
    fn bg_call_query(
        callback: *mut c_void,
        uid: i32,
        task: *mut Task,
        tid: i32,
        pid: i32,
        reason: i32,
    );
}

static STATE_LOCK: IrqLock = IrqLock::new();
static LAST_ASYNC_WARNING: AtomicI64 = AtomicI64::new(0);

struct MutexGuard(*mut bindings::mutex);

impl MutexGuard {
    unsafe fn lock(mutex: *mut c_void) -> Self {
        let mutex = mutex.cast();
        // SAFETY: the caller retains the initialized Binder mutex and may sleep.
        unsafe { bindings::mutex_lock(mutex) };
        Self(mutex)
    }
}

impl Drop for MutexGuard {
    fn drop(&mut self) {
        // SAFETY: this nontransferable guard owns the native lock on this task.
        unsafe { bindings::mutex_unlock(self.0) };
    }
}

fn copy_request(address: usize, output: &mut [u8]) -> bool {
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
            kernel::bindings::_copy_from_user(dest, src, len as _) == 0
        }
    }
}

unsafe fn debug_log(src: *mut Task, dst: *mut Task, code: i32, desc: *const u8) {
    // SAFETY: both task references and the terminated description remain live until printk returns.
    unsafe {
        bindings::_printk(c_str!("\x013millet_kernel calleruid:%d callerPid:%d targetUid:%d targetPid:%d  code:%d  desc:%s").as_char_ptr(),
            uid(src) as i32, tgid(src), uid(dst) as i32, tgid(dst), code, desc);
    }
}

#[derive(Clone, Copy)]
struct State {
    set: Oem,
    head: *mut c_void,
    mutex: *mut c_void,
    got: bool,
}

struct Shared(UnsafeCell<State>);

// SAFETY: STATE is accessed only while holding its IRQ-safe publication lock.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State {
    set: Oem::zero(),
    head: ptr::null_mut(),
    mutex: ptr::null_mut(),
    got: false,
}));

fn snapshot() -> State {
    let flags = STATE_LOCK.lock();
    // SAFETY: the IRQ-safe publication guard serializes access to the initialized Binder state.
    let state = unsafe { *STATE.0.get() };
    drop(flags);
    state
}

fn read_side() -> SrcuRead {
    // SAFETY: C initializes this persistent domain before any hook can be registered.
    unsafe { SrcuRead::lock(ptr::addr_of_mut!(bg_callbacks).cast()) }
}

fn drain() {
    // SAFETY: no publication lock or read-side guard is held during this module's removal.
    unsafe { bindings::synchronize_srcu(ptr::addr_of_mut!(bg_callbacks).cast()) };
}

struct Hook;

static HOOK: Hook = Hook;

unsafe fn oem_register_binder_hook_rust(set: *mut Oem) {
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

unsafe fn oem_unregister_binder_hook_rust(set: *const Oem) {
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

lunar::vendor_hook! {
    /// Capture the global Binder process list and its mutex, in init_net's driver.
    struct Preset: android_vh_binder_preset as millet_binder_preset(
        _hook: &Hook, head: *mut c_void, mutex: *mut c_void, _proc: *mut c_void,
    ) => on_preset;
}

fn on_preset(_hook: &Hook, head: *mut c_void, mutex: *mut c_void, _proc: *mut c_void) {
    // SAFETY: the statically initialized publication lock is not held on hook entry.
    let flags = STATE_LOCK.lock();
    // SAFETY: the publication lock excludes every other access to the initialized STATE.
    let state = unsafe { &mut *STATE.0.get() };
    if !state.got {
        if !head.is_null() {
            state.head = head;
        }
        if !mutex.is_null() {
            state.mutex = mutex;
        }
        // Safety deviation: don't seal an incomplete first preset forever.
        state.got = !state.head.is_null() && !state.mutex.is_null();
    }
    // SAFETY: this releases the matching acquisition after the exclusive STATE borrow ends.
    drop(flags);
}

lunar::vendor_hook! {
    /// Wrapping u64 threshold arithmetic; never changes should_fail.
    struct Alloc: android_vh_binder_alloc_new_buf_locked as millet_binder_alloc(
        _hook: &Hook, size: usize, space: *mut usize, is_async: c_int, _should_fail: *mut bool,
    ) => on_alloc;
}

fn on_alloc(
    _hook: &Hook,
    size: usize,
    space: *mut usize,
    is_async: c_int,
    _should_fail: *mut bool,
) {
    if is_async == 0 || space.is_null() {
        return;
    }
    // SAFETY: the allocator hook supplies its live free_async_space under its mutex.
    let free = unsafe { space.read_volatile() };
    let warn = STOCK_OS3 && free <= size.wrapping_add(0x10000) && async_warning_due();
    let _read = read_side();
    let set = snapshot().set;
    let report = !set.overflow.is_null()
        && ((free as u64) < set.threshold.wrapping_mul((size as u64).wrapping_add(104))
            || (free as u64) < set.space);
    if !warn && !report {
        return;
    }
    // SAFETY: the allocator hook retains the owner and current lives through the hook.
    // SRCU retains the typed overflow callback when report is true.
    unsafe {
        let (owner, owner_pid) = bg_alloc_owner(space);
        let caller = current();
        let caller_pid = pid(caller);
        if warn {
            pr_info!(
                "MIUI async transaction from {:5}:{:5} to {:5}:0 apply:{} free:{}, may fail!\n",
                tgid(caller),
                caller_pid,
                owner_pid,
                size,
                free
            );
        }
        if report && !owner.is_null() {
            bg_call_send(set.overflow, owner, caller, caller_pid, false, 0);
        }
    }
}

fn async_warning_due() -> bool {
    // SAFETY: the monotonic clock may be read in the allocator hook's atomic context.
    let now = unsafe { bindings::ktime_get() };
    LAST_ASYNC_WARNING
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            (now.saturating_sub(last) >= 5_000_000_000).then_some(now)
        })
        .is_ok()
}

lunar::vendor_hook! {
    /// Stock mi_binder_replay, including its original UID partition downstream.
    struct Reply: android_vh_binder_reply as millet_binder_reply(
        _hook: &Hook, target: *mut c_void, proc: *mut c_void,
        thread: *mut c_void, request: *mut c_void,
    ) => on_reply;
}

fn on_reply(
    _hook: &Hook,
    target: *mut c_void,
    proc: *mut c_void,
    thread: *mut c_void,
    request: *mut c_void,
) {
    let _read = read_side();
    let callback = snapshot().set.reply;
    if callback.is_null()
        || target.is_null()
        || proc.is_null()
        || thread.is_null()
        || request.is_null()
    {
        return;
    }
    // SAFETY: the legacy reply hook retains the non-null target for this invocation.
    let dst = unsafe { bg_proc_task(target) };
    if !dst.is_null() {
        // SAFETY: r73 lends an initialized request from the caller's stack to this probe.
        let request = unsafe { Request::borrow(request) };
        // SAFETY: SRCU retains the typed callback; the hook retains its process/thread/request.
        unsafe {
            bg_call_send(
                callback,
                dst,
                bg_proc_task(proc),
                bg_thread_pid(thread),
                request.oneway(),
                request.code(),
            )
        };
    }
}

lunar::vendor_hook! {
    /// Six-argument transaction callback; retain tracepoint preemption state.
    struct Transaction: android_vh_binder_trans as millet_binder_trans(
        _hook: &Hook, target: *mut c_void, proc: *mut c_void,
        thread: *mut c_void, request: *mut c_void,
    ) => on_transaction;
}

fn on_transaction(
    _hook: &Hook,
    target: *mut c_void,
    proc: *mut c_void,
    thread: *mut c_void,
    request: *mut c_void,
) {
    if target.is_null() || proc.is_null() || thread.is_null() || request.is_null() {
        return;
    }
    let _read = read_side();
    let callback = snapshot().set.transaction;
    // SAFETY: the legacy transaction hook retains its non-null target through this call.
    let dst = unsafe { bg_proc_task(target) };
    if !callback.is_null() && !dst.is_null() {
        // Safety deviation: never manually lower preempt_count. The pinned
        // reset API below uses target.inner_lock without a sleeping mutex,
        // relying on the tmp_ref held by this r73 hook's caller.
        // SAFETY: SRCU retains the typed callback; the hook retains each non-null argument.
        unsafe {
            let (oneway, code) = {
                let snapshot = Request::borrow(request);
                (snapshot.oneway(), snapshot.code())
            };
            bg_call_trans(
                callback,
                dst,
                bg_proc_task(proc),
                bg_thread_pid(thread),
                oneway,
                code,
                target,
            )
        };
    }
    // SAFETY: the caller's initialized stack request is still live; no foreign callback
    // runs while this borrow is held, and the debug path does not publish it.
    let request = unsafe { Request::borrow(request) };
    transaction_debug(dst, proc, request);
}

fn transaction_debug(dst: *mut Task, proc: *mut c_void, request: Request<'_>) {
    if debug_value() == 0
        || dst.is_null()
        || !request.oneway()
        // SAFETY: the binder hook keeps the non-null destination task alive.
        || unsafe { uid(dst) <= 10000 || !frozen(dst) }
    {
        return;
    }
    // SAFETY: the native process pin or held global mutex retains this process and its task reference.
    let src = unsafe { bg_proc_task(proc) };
    if src.is_null() {
        return;
    }
    let mut raw = [0u8; 140];
    let mut desc = [0u8; 140];
    let n = request.size().min(140);
    if !copy_request(request.user_buffer(), &mut raw[..n]) {
        return;
    }
    let mut i = 0;
    if n >= 18 {
        while i < 62 && 17 + 2 * i < n && raw[16 + 2 * i] != 0 {
            desc[i] = raw[16 + 2 * i];
            i += 1;
        }
    }
    // SAFETY: Binder retains the tasks and request; desc is a terminated byte array.
    unsafe { debug_log(src, dst, request.code(), desc.as_ptr()) };
}

lunar::vendor_hook! {
    /// The r73 caller holds proc.inner_lock throughout this hook.
    struct Wait: android_vh_binder_wait_for_work as millet_binder_wait(
        _hook: &Hook, _do_proc_work: bool, thread: *mut c_void, proc: *mut c_void,
    ) => on_wait;
}

fn on_wait(_hook: &Hook, _do_proc_work: bool, thread: *mut c_void, proc: *mut c_void) {
    if thread.is_null() || proc.is_null() {
        return;
    }
    let _read = read_side();
    let callback = snapshot().set.wait;
    if callback.is_null() {
        return;
    }
    // binder_wait_for_work() already holds this lock. Reacquiring it
    // would deadlock; it keeps this one stack pointer alive for the hook.
    // SAFETY: the caller's inner lock protects this live thread and its transaction stack.
    let stack = unsafe { bg_thread_stack(thread) };
    // SAFETY: thread remains live under the caller's inner lock while reading its dead flag.
    if stack.is_null() || unsafe { bg_thread_dead(thread) } {
        return;
    }
    // SAFETY: the source inner lock retains the stack transaction while its lock is acquired.
    let transaction_guard = unsafe { bg_trans_lock(stack) };
    // SAFETY: the live transaction is locked while its target pointer is sampled.
    let target = unsafe { bg_trans_proc(stack) };
    let dst = if target.is_null() {
        ptr::null_mut()
    } else {
        // SAFETY: the locked transaction retains its non-null target while reading its task.
        unsafe { bg_proc_task(target) }
    };
    // SAFETY: the transaction lock retains dst during this nullable task-reference attempt.
    let live = unsafe { get(dst) };
    // SAFETY: the transaction remains locked while reading initialized flags.
    let flags = unsafe { bg_trans_flags(stack) };
    // SAFETY: the transaction remains locked while reading its initialized code.
    let code = unsafe { bg_trans_code(stack) };
    // SAFETY: this matches the stack transaction lock acquired above in the same context.
    drop(transaction_guard);
    if live {
        // SAFETY: SRCU retains the typed callback, the hook retains proc/thread, and dst is pinned.
        unsafe {
            bg_call_send(
                callback,
                dst,
                bg_proc_task(proc),
                bg_thread_pid(thread),
                flags & 1 != 0,
                code,
            );
            put(dst);
        }
    }
}

unsafe fn reset_isfrozen_rust(srcuid: u32, pid: c_int, found: c_int, target: *mut c_void) -> c_int {
    let _read = read_side();
    let state = snapshot();
    if state.head.is_null() || state.mutex.is_null() {
        return 0;
    }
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
    if target.is_null() || lunar::task::irqs_disabled() {
        return 0;
    }
    // SAFETY: the paired preset supplies Binder's permanent list mutex; this is a sleepable caller.
    let mutex_guard = unsafe { MutexGuard::lock(state.mutex) };
    // SAFETY: the export caller retains the target and enters without target.inner_lock.
    let result = unsafe { reset_target(srcuid, found, target) };
    drop(mutex_guard);
    result
}

// Caller guarantees target's lifetime and does not hold its inner_lock.
// is_frozen is protected by inner_lock, including in binder_ioctl_freeze.
unsafe fn reset_target(srcuid: u32, found: c_int, target: *mut c_void) -> c_int {
    // SAFETY: the native target pin or global mutex retains this process; its inner_lock is not held yet.
    let _guard = unsafe { bg_proc_lock(target) };
    // SAFETY: the native process pin or held global mutex retains this process and its task reference.
    let result = if unsafe { bg_proc_task(target) }.is_null() {
        0
    // SAFETY: the live target's inner_lock protects its native frozen byte.
    } else if unsafe { bg_proc_frozen(target) } != 1 {
        2
    } else if found == 0 {
        0
    } else {
        // SAFETY: the live target's inner_lock protects its native frozen byte.
        unsafe { bg_proc_thaw(target) };
        pr_err!(
            "millet reset_isfrozen sruid={} pid={}:\n",
            srcuid as i32,
            // SAFETY: the native process pin or held global mutex retains this process and its task reference.
            unsafe { bg_proc_pid(target) }
        );
        1
    };
    result
}

/// Internal transaction callback API. The r73 caller holds target.tmp_ref
/// across android_vh_binder_trans and calls it without either inner_lock.
/// That pin replaces the lifetime protection from the global Binder mutex:
/// no list is traversed, and only the inner-lock-protected byte is changed.
unsafe fn millet_reset_isfrozen_pinned_rust(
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
    let _read = read_side();
    let state = snapshot();
    if state.head.is_null()
        || state.mutex.is_null()
        || target.is_null()
        || lunar::task::irqs_disabled()
    {
        return 0;
    }
    // SAFETY: the export caller retains the target and enters without target.inner_lock.
    unsafe { reset_target(srcuid, found, target) }
}

// The carry crosses all todo work and all threads of this one proc, as stock.
// Caller holds proc.inner_lock; each transaction uses its own stable lock.
unsafe fn work_busy(head: *mut c_void, thread: *mut c_void, carry: &mut i32) -> bool {
    // SAFETY: the caller's inner_lock stabilizes work links and retains queued transactions.
    // Transaction entries are type-checked, and target fields are inspected under trans.lock.
    unsafe {
        let mut work = bg_work_first(head);
        while !work.is_null() {
            if bg_work_type(work) == 1 {
                let trans = bg_work_transaction(work);
                if !trans.is_null() {
                    let guard = bg_trans_lock(trans);
                    if bg_trans_thread(trans) == thread {
                        *carry = bg_trans_need_reply(trans) as i32;
                    }
                    drop(guard);
                    if *carry == 1 {
                        return true;
                    }
                }
            }
            work = bg_work_next(head, work);
        }
    }
    false
}

unsafe fn proc_busy(proc: *mut c_void, modern: bool) -> bool {
    // SAFETY: the native process pin or held global mutex retains this process and its task reference.
    if unsafe { bg_proc_task(proc) }.is_null() {
        return false;
    }
    // SAFETY: the native target pin or global mutex retains this process; its inner_lock is not held yet.
    let _guard = unsafe { bg_proc_lock(proc) };
    let mut carry = -1;
    let mut busy = false;
    // SAFETY: the native pin or global mutex retains proc; inner_lock stabilizes the tree,
    // todo lists, and stack transactions. Each non-null transaction is locked before use.
    unsafe {
        if !bg_proc_task(proc).is_null() {
            let head = bg_proc_todo(proc);
            busy = if modern {
                work_busy(head, ptr::null_mut(), &mut carry)
            } else {
                !bg_work_first(head).is_null()
            };
        }
        let mut thread = bg_thread_first(proc);
        while !busy && !thread.is_null() {
            if !bg_thread_task(thread).is_null() {
                let head = bg_thread_todo(thread);
                busy = if modern {
                    work_busy(head, thread, &mut carry)
                } else {
                    !bg_work_first(head).is_null()
                };
                if !busy {
                    let stack = bg_thread_stack(thread);
                    if !stack.is_null() {
                        let guard = bg_trans_lock(stack);
                        if bg_trans_thread(stack) == thread {
                            if modern {
                                carry = bg_trans_need_reply(stack) as i32;
                                busy = carry == 1;
                            } else {
                                busy = true;
                            }
                        }
                        drop(guard);
                    }
                }
            }
            thread = bg_thread_next(thread);
        }
    }
    busy
}

fn query_binder_app_stat_rust(uid: c_int) {
    let _read = read_side();
    let state = snapshot();
    if state.set.query.is_null() || state.head.is_null() || state.mutex.is_null() {
        return;
    }
    // Netlink calls this in process context. Do not sleep for a bad external
    // caller in atomic context (the stock API has no such guard).
    if lunar::task::preempt_count() != 0 || lunar::task::irqs_disabled() {
        return;
    }
    // SAFETY: the paired preset supplies Binder's permanent list mutex; this is a sleepable caller.
    let mutex_guard = unsafe { MutexGuard::lock(state.mutex) };
    // SAFETY: the matching global mutex retains the Binder process list and stabilizes its links.
    let mut proc = unsafe { bg_proc_first(state.head) };
    let mut busy = false;
    while !proc.is_null() {
        // SAFETY: the native process pin or held global mutex retains this process and its task reference.
        let task = unsafe { bg_proc_task(proc) };
        // SAFETY: the live process holds a task reference, and RCU protects the credential read.
        if !task.is_null() && unsafe { crate::ffi::uid(task) } == uid as u32 {
            // Do not short-circuit the hlist after a busy proc. The per-proc
            // switch is re-read, including the exact byte == 1 condition.
            // SAFETY: the global mutex retains this listed process while the callback takes inner_lock.
            if unsafe { proc_busy(proc, binder_switch() == 1) } {
                busy = true;
            }
        }
        // SAFETY: the matching global mutex retains the Binder process list and stabilizes its links.
        proc = unsafe { bg_proc_next(proc) };
    }
    let current = current();
    // Keep one coherent callback for the whole invocation, protected by SRCU.
    // SAFETY: SRCU retains the query callback and Binder's captured mutex remains held; current stays live.
    unsafe {
        bg_call_query(state.set.query, uid, current, 0, pid(current), busy as i32);
    }
    drop(mutex_guard);
}

lunar::export! {
    unsafe fn oem_register_binder_hook(set: *mut Oem) => oem_register_binder_hook_rust;
}

lunar::export! {
    unsafe fn oem_unregister_binder_hook(set: *const Oem) => oem_unregister_binder_hook_rust;
}

lunar::export! {
    fn query_binder_app_stat(uid: i32) => query_binder_app_stat_rust;
}

lunar::export! {
    unsafe fn reset_isfrozen(uid: i32, pid: i32, found: i32, proc: *mut c_void) -> i32 => reset_export;
}

unsafe fn reset_export(uid: i32, pid: i32, found: i32, proc: *mut c_void) -> i32 {
    // SAFETY: the C export caller retains the target and enters without either Binder inner lock.
    unsafe { reset_isfrozen_rust(uid as u32, pid, found, proc) }
}

lunar::export! {
    unsafe fn millet_reset_isfrozen_pinned(uid: u32, pid: i32, found: i32, proc: *mut c_void) -> i32 => millet_reset_isfrozen_pinned_rust;
}

pub(crate) struct Registrations {
    preset: Option<Registration<Preset>>,
    wait: Option<Registration<Wait>>,
    transaction: Option<Registration<Transaction>>,
    reply: Option<Registration<Reply>>,
    alloc: Option<Registration<Alloc>>,
}

impl Registrations {
    pub(crate) fn new() -> Result<Self> {
        let alloc = Registration::<Alloc>::new_static(&HOOK)?;
        let reply = Registration::<Reply>::new_static(&HOOK)?;
        let transaction = Registration::<Transaction>::new_static(&HOOK)?;
        let wait = Registration::<Wait>::new_static(&HOOK)?;
        let preset = Registration::<Preset>::new_static(&HOOK)?;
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
        let guard = STATE_LOCK.lock();
        // SAFETY: the lock excludes all other accesses to this state, even during teardown.
        unsafe {
            *STATE.0.get() = State {
                set: Oem::zero(),
                head: ptr::null_mut(),
                mutex: ptr::null_mut(),
                got: false,
            }
        };
        drop(guard);
        drain();
    }
}

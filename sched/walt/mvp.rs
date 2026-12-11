// SPDX-License-Identifier: GPL-2.0-only

//! WALT's MVP queue: the fair tasks that run ahead of CFS order on their runqueue, for how long
//! and in which order; the binder hooks that mark binder low latency and pass the strict boost
//! along a transaction; and the runqueue task counts of walt.c's enqueue and dequeue.
//!
//! A higher MVP priority preempts a lower one. A lower priority gets a longer slice, as those
//! tasks do the heavy work: binders preempt long running related thread group tasks but lose
//! their rank within 3 ms, while the group tasks run longer.
#![deny(unsafe_code)]
use lunar::{
    binder::{
        Pending,
        Transaction, //
    },
    ffi::c_int,
    sched::RqLocked,
    task::{
        self,
        OnRq,
        Task, //
    }, //
};

use crate::ffi::{
    avg,
    mvp::{
        self as ffi,
        Linked,
        MvpTask,
        Next,
        Unlinked,
        Wakeup,
        WaltRq, //
    }, //
};

pub(crate) mod locking;

/// C `MAX_MVP_TIME_NS`: how long MVP tasks may run in a row before the runqueue throttles them.
const MAX_MVP_TIME_NS: u64 = 500_000_000;

/// C `MVP_THROTTLE_TIME_NS`: how long the throttle lasts.
const MVP_THROTTLE_TIME_NS: u64 = 100_000_000;

/// The data of the binder hooks, which C registered with NULL.
static PROBE: () = ();

/// C `walt_get_mvp_task_prio(p)`: the MVP priority that the task qualifies for now, highest
/// reason first.
fn task_prio(task: MvpTask<'_>) -> c_int {
    if task.pipeline_low_latency() {
        return ffi::PIPELINE;
    }
    if task.procfs_low_latency() {
        return ffi::LL;
    }
    if task.per_task_boost() == ffi::BOOST_STRICT_MAX {
        return ffi::TASK_BOOST;
    }
    if task.binder_low_latency() {
        return ffi::BINDER;
    }
    if task.rtg_high_prio() {
        return ffi::RTG;
    }
    // Pass the task level only to the fallback policy.
    if cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) {
        return task.oem_priority();
    }
    ffi::NOT_MVP
}

/// C `walt_cfs_mvp_task_limit(p)`: how long the task may stay MVP, by its current `mvp_prio`.
fn task_limit(task: MvpTask<'_>) -> u32 {
    // Binder MVP tasks are high prio but have only a single slice.
    if task.mvp_prio() == ffi::BINDER {
        return ffi::SLICE;
    }
    if task.mvp_prio() == ffi::PIPELINE {
        return 2 * ffi::LIMIT;
    }
    ffi::LIMIT
}

/// C `walt_cfs_deactivate_mvp_task(rq, p)`: takes the task off its runqueue's MVP queue.
pub(crate) fn deactivate(task: Linked<'_>) {
    let wrq = task.wrq();
    let task = task.unlink();
    task.boost_drop();
    task.set_mvp_prio(ffi::NOT_MVP);
    wrq.set_count(wrq.count().wrapping_sub(1));
}

/// C `walt_cfs_account_mvp_runtime(rq, curr)`: charges the running MVP task and the runqueue's
/// run of MVP tasks.
///
/// The runqueue throttles its MVP tasks once they ran `MAX_MVP_TIME_NS` in a row, for
/// `MVP_THROTTLE_TIME_NS`. Then one of three things happens to the task: it used up its limit
/// and loses its rank (a non-MVP task may preempt it), its slice expired and it goes behind the
/// other tasks of its rank (another MVP task may preempt it), or it keeps running.
fn account_runtime(curr: Linked<'_>) {
    let wrq = curr.wrq();
    let task = curr.task();
    wrq.assert_held();
    // The scheduler updates the clock in the tick, but drops the lock before it calls the
    // vendor hook, and another lock and unlock may have reset the update flags since.
    if !wrq.clock_updated() {
        wrq.update_clock();
    }
    let throttle = wrq.throttle();
    if throttle != 0 {
        if wrq.clock().wrapping_sub(throttle) > MVP_THROTTLE_TIME_NS {
            wrq.set_skip(false);
            wrq.set_throttle(0);
        }
    } else {
        let arrival = wrq.arrival();
        if arrival != 0 && wrq.clock().wrapping_sub(arrival) > MAX_MVP_TIME_NS {
            wrq.set_skip(true);
            wrq.set_arrival(0);
            wrq.set_throttle(wrq.clock());
        }
    }
    // Keep accounting while throttled if the scheduler core picked an MVP task to run anyway.
    let runtime = task.runtime();
    let total_snapshot = task.total_snapshot();
    let total = if runtime > total_snapshot {
        runtime - total_snapshot
    } else {
        0
    };
    task.set_total_exec(total);
    let slice_snapshot = task.slice_snapshot();
    let slice = if runtime > slice_snapshot {
        runtime - slice_snapshot
    } else {
        0
    };
    let slice_len = if task.mvp_prio() == ffi::PIPELINE {
        ffi::LIMIT
    } else {
        ffi::SLICE
    };
    if slice < u64::from(slice_len) {
        return;
    }
    task.set_slice_snapshot(runtime);
    let limit = task_limit(task);
    if total > u64::from(limit) {
        deactivate(curr);
        ffi::trace_deactivate(task, limit);
        return;
    }
    if wrq.count() == 1 {
        return;
    }
    curr.requeue();
}

/// C `walt_cfs_enqueue_task(rq, p)`: queues a fair task that walt.c enqueues as an MVP task if
/// it is one.
pub(crate) fn enqueue_task(task: Unlinked<'_>) {
    let wts = task.task();
    let mut mvp_prio = task_prio(wts);
    let walt_prio = mvp_prio;
    if cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) {
        wts.oem_trace_enqueue_priority(&mut mvp_prio);
    }
    if mvp_prio == ffi::NOT_MVP {
        return;
    }
    // A task that was MVP and lost its rank (a migration, or a dequeue and enqueue for a
    // priority or class change) stays demoted until it sleeps. The limit is that of the
    // task's previous mvp_prio, as in C.
    if wts.total_exec() > u64::from(task_limit(wts)) {
        return;
    }
    wts.set_mvp_prio(mvp_prio);
    task.insert(wts.on_cpu() != 0);
    wts.boost_grant(mvp_prio, walt_prio);
    // From a fresh rank on (queued after a sleep), the slice and the limit count from here.
    if wts.total_exec() == 0 {
        let runtime = wts.runtime();
        wts.set_total_snapshot(runtime);
        wts.set_slice_snapshot(runtime);
    }
}

/// C `walt_cfs_dequeue_task(rq, p)`: takes a fair task that walt.c dequeues off the MVP queue.
pub(crate) fn dequeue_task(task: MvpTask<'_>, linked: Option<Linked<'_>>) {
    if let Some(linked) = linked {
        deactivate(linked);
    }
    // A task that sleeps starts from scratch when it wakes; one that stays runnable (a dequeue
    // and enqueue on the runqueue) keeps its runtime.
    if !task.running() {
        task.set_total_exec(0);
    }
}

/// C `walt_cfs_tick(rq)`: charges the running MVP task and reschedules once it is no longer
/// first, or the throttle changed, so that the scheduler may pick another task.
pub(crate) fn tick(wrq: WaltRq<'_>) {
    let Some(curr) = wrq.linked_curr() else {
        return;
    };
    let task = curr.task();
    let skip = wrq.skip();
    account_runtime(curr);
    if (skip != wrq.skip() || !wrq.heads(task)) && wrq.rq().cfs_nr_running() > 1 {
        wrq.resched();
    }
}

/// C `walt_cfs_check_preempt_wakeup_fair()`: decides the preemption of a wakeup for MVP tasks,
/// or leaves it to CFS (`preempt` and `nopreempt` both false).
pub(crate) fn check_preempt_wakeup_fair(
    wakeup: &Wakeup<'_>,
    preempt: &mut bool,
    nopreempt: &mut bool,
) {
    let wrq = WaltRq::of(wakeup.rq());
    let task = MvpTask::new(wakeup.task());
    let curr_task = wrq.curr();
    if avg::disabled() || avg::quiet() {
        return;
    }
    if cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) {
        wakeup.oem_check(preempt, nopreempt);
    }
    if *preempt || *nopreempt {
        return;
    }
    let task_is_mvp = task.linked();
    // The running task is not MVP: the decision is simple.
    let Some(curr) = wrq.linked_curr() else {
        if task_is_mvp && !wrq.skip() {
            preempt_by(task, preempt);
        }
        return;
    };
    // The running task is MVP: charge it first.
    let skip = wrq.skip();
    account_runtime(curr);
    // C also compares the two mvp_prio, which a task that runs ahead of a waking one of higher
    // rank already covers by no longer heading the queue.
    let resched =
        skip != wrq.skip() || !wrq.heads(curr_task) || task.mvp_prio() > curr_task.mvp_prio();
    // A running task that may no longer run was picked ahead of CFS order for its rank: drive a
    // preemption so that the scheduler picks again, the first MVP task included.
    if resched {
        preempt_by(task, preempt);
        return;
    }
    // The running task heads the queue: no preemption.
    *nopreempt = true;
    ffi::trace_wakeup_nopreempt(curr_task, task_limit(curr_task));
}

/// The `preempt:` exit of C `walt_cfs_check_preempt_wakeup_fair()`.
fn preempt_by(task: MvpTask<'_>, preempt: &mut bool) {
    *preempt = true;
    ffi::trace_wakeup_preempt(task, task_limit(task));
}

/// C `walt_cfs_replace_next_task_fair()`: runs the first task of the MVP queue instead of the
/// task that CFS picked, unless the runqueue throttles its MVP tasks.
pub(crate) fn replace_next_task_fair(next: &mut Next<'_>, prev: &Task) {
    let wrq = next.wrq();
    let mut privilege_disable = false;
    let mut handled = false;
    // Run the privilege hook before checking the scheduler state.
    if cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) {
        ffi::oem_trace_privilege_state(wrq.rq(), &mut privilege_disable);
    }
    if privilege_disable {
        return;
    }
    if avg::disabled() || avg::quiet() {
        return;
    }
    if cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS) {
        next.oem_replace(&mut handled, prev);
    }
    if handled {
        return;
    }
    check_pick(wrq.rq(), next.task(), prev);
    if wrq.skip() {
        return;
    }
    let Some(mvp) = next.pick_mvp() else {
        wrq.set_arrival(0);
        return;
    };
    // The first MVP task of a run arrives. C updates the clock here, in the pick.
    if wrq.arrival() == 0 {
        wrq.update_clock();
        wrq.set_arrival(wrq.clock());
    }
    check_pick(wrq.rq(), Some(mvp.task()), prev);
    ffi::trace_pick_next(mvp, task_limit(mvp));
}

/// The check of C `walt_cfs_replace_next_task_fair()` that the picked task, other than `prev`,
/// is queued on this runqueue and not running.
fn check_pick(rq: &RqLocked, task: Option<&Task>, prev: &Task) {
    let Some(task) = task else {
        return;
    };
    if core::ptr::eq(task, prev) {
        return;
    }
    if ffi::on_cpu(task) == 1
        || matches!(task.on_rq(), OnRq::No | OnRq::Migrating)
        || task.cpu() != rq.cpu()
    {
        ffi::report_pick(rq, task);
    }
}

/// C `inc_rq_walt_stats(rq, p)`: counts a fair task that walt.c enqueues.
pub(crate) fn inc_stats(wrq: WaltRq<'_>, task: MvpTask<'_>) {
    if task.misfit() {
        wrq.set_nr_big(wrq.nr_big().wrapping_add(1));
    }
    let rtg_high_prio = task.rtg_high_prio();
    task.set_counted_rtg_high_prio(rtg_high_prio);
    if rtg_high_prio {
        wrq.set_nr_rtg_high_prio(wrq.nr_rtg_high_prio().wrapping_add(1));
    }
    if task.flag(ffi::TRAILBLAZER_BIT) {
        wrq.set_nr_trailblazer(wrq.nr_trailblazer().wrapping_add(1));
    }
    if task.flag(ffi::GIANT_BIT) {
        wrq.set_nr_giant(wrq.nr_giant().wrapping_add(1));
    }
}

/// C `dec_rq_walt_stats(rq, p)`: uncounts a fair task that walt.c dequeues.
pub(crate) fn dec_stats(wrq: WaltRq<'_>, task: MvpTask<'_>) {
    if task.misfit() {
        wrq.set_nr_big(wrq.nr_big().wrapping_sub(1));
    }
    if task.counted_rtg_high_prio() {
        wrq.set_nr_rtg_high_prio(wrq.nr_rtg_high_prio().wrapping_sub(1));
    }
    if task.flag(ffi::TRAILBLAZER_BIT) {
        wrq.set_nr_trailblazer(wrq.nr_trailblazer().wrapping_sub(1));
    }
    if task.flag(ffi::GIANT_BIT) {
        wrq.set_nr_giant(wrq.nr_giant().wrapping_sub(1));
    }
    if wrq.nr_giant() < 0 {
        wrq.set_nr_giant(0);
    }
    if wrq.nr_big() < 0 || wrq.nr_trailblazer() < 0 {
        wrq.check_counts();
    }
}

/// Registers the binder hooks, then the fair class hooks, in C's order, ignoring failures as C
/// did. WALT never unloads and C never unregistered them, so the registrations are kept.
pub(crate) fn init() {
    if let Ok(registration) = binder_set_priority::register(&PROBE) {
        core::mem::forget(registration);
    }
    if let Ok(registration) = binder_restore_priority::register(&PROBE) {
        core::mem::forget(registration);
    }
    ffi::register_hooks();
}

/// Gives a synchronous transaction from a strictly boosted thread the strict boost of its
/// target thread, saving the target's own boost in the transaction, and marks the target as a
/// binder low latency task when the two threads are related as below.
#[lunar::hook(android_vh_binder_set_priority)]
fn binder_set_priority(_data: &(), t: &Pending, task: &Task) {
    let current = task::current();
    let target = MvpTask::new(task);
    let caller = MvpTask::new(&current);
    if avg::disabled() || avg::quiet() {
        return;
    }
    if t.need_reply() && caller.boost() == ffi::BOOST_STRICT_MAX {
        // C stores the int in the u64 vendor word, sign-extended.
        t.set_vendor_data(target.boost() as u64);
        target.set_boost(ffi::BOOST_STRICT_MAX);
    }
    if core::ptr::eq(task, &*current) {
        return;
    }
    // A binder thread whose flag one caller set and the timer did not clear yet loses it when
    // a caller that does not qualify uses it: the flag is cleared only here.
    if (caller.in_group() && target.leader_prio() < ffi::MAX_RT_PRIO)
        || task_prio(caller) == ffi::LL
        || (caller.leader_prio() < ffi::MAX_RT_PRIO && target.in_group())
    {
        target.set_low_latency(target.low_latency() | ffi::BINDER_BIT);
    } else {
        target.set_low_latency(target.low_latency() & !ffi::BINDER_BIT);
    }
}

/// Gives the replying thread back the boost that the transaction saved, if it still has the
/// strict boost.
///
/// 6.18 dropped the task argument and binder restores the calling thread; 6.12 passes current
/// at every call, and the catalogue lends no task, so both restore current.
#[lunar::hook(android_vh_binder_restore_priority)]
fn binder_restore_priority(_data: &(), t: Option<&Transaction>) {
    let current = task::current();
    let wts = MvpTask::new(&current);
    if avg::disabled() {
        return;
    }
    let Some(t) = t else {
        return;
    };
    if !avg::quiet() && wts.boost() == ffi::BOOST_STRICT_MAX {
        // C truncates the u64 vendor word to the int.
        wts.set_boost(t.vendor_data() as c_int);
    }
}

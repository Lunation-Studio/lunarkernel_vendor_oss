// SPDX-License-Identifier: GPL-2.0-only

//! WALT load balancing: the misfit active balance and rotation of the tick, newidle balance and
//! its realtime pull, the migration and busiest-queue hooks of the fair class load balancer,
//! the nohz kick decision and thermal oscillation.
#![deny(unsafe_code)]
use lunar::{
    cpumask::CpuId,
    ffi::{
        c_int,
        c_uint, //
    },
    sched::Rq,
    sync::rcu,
    task::Task, //
};

use crate::ffi::{
    avg,
    boost,
    lb::{
        self as ffi,
        Cpu,
        Migration,
        Pinned,
        State,
        Tick,
        Traced,
        Unpinned, //
    }, //
};

pub(crate) use busiest::{
    find_busiest_queue,
    new_ilb, //
};

mod busiest;

/// C `WALT_ROTATION_THRESHOLD_NS`.
const ROTATION_THRESHOLD_NS: u64 = 16_000_000;

/// C `WALT_RT_PULL_THRESHOLD_NS`.
const RT_PULL_THRESHOLD_NS: u64 = 250_000;

/// C `NEWIDLE_BALANCE_THRESHOLD`, similar to `sysctl_sched_migration_cost`.
const NEWIDLE_BALANCE_THRESHOLD: u64 = 500_000;

/// How many eligible tasks one scan of the source runqueue compares (C `task_visited > 5`).
const VISIT_LIMIT: u32 = 5;

/// C `check_for_higher_capacity(cpu1, cpu2)`.
#[inline(always)]
fn higher_capacity(cpu1: Cpu, cpu2: Cpu) -> bool {
    if cpu1.partly_halted() && cpu2.min_cluster() {
        return false;
    }
    if cpu1.min_cluster() && cpu2.partly_halted() {
        return false;
    }
    cpu1.capacity_orig() > cpu2.capacity_orig()
}

/// C `walt_lb_check_for_rotation()`, under `walt_lb_migration_lock`.
fn check_for_rotation(src: Cpu, migration: &Migration<'_>) {
    let rcu = migration.read_side();
    let mut max_wait = 0u64;
    let mut max_run = 0u64;
    let mut deserved: Option<CpuId> = None;
    let mut dst: Option<Cpu> = None;
    if !src.min_cluster() {
        return;
    }
    // Use rq->clock directly instead of rq_clock() since we do not have the rq lock and
    // rq->clock was updated in the tick callpath.
    let wc = src.clock();
    for cpu in crate::ffi::possible_cpus().map(Cpu::new) {
        if !cpu.min_cluster() {
            break;
        }
        if cpu.reserved() {
            continue;
        }
        if cpu.misfit_task_load() == 0 {
            continue;
        }
        let Some(curr) = cpu.curr(rcu) else {
            continue;
        };
        if !ffi::fair(curr) {
            continue;
        }
        let wait = wc.wrapping_sub(ffi::last_enqueued(curr));
        if wait > max_wait {
            max_wait = wait;
            deserved = Some(cpu.id());
        }
    }
    if deserved != Some(src.id()) {
        return;
    }
    for cpu in crate::ffi::possible_cpus().map(Cpu::new) {
        if cpu.min_cluster() {
            continue;
        }
        if cpu.reserved() {
            continue;
        }
        let Some(curr) = cpu.curr(rcu) else {
            continue;
        };
        if !ffi::fair(curr) {
            continue;
        }
        if cpu.rq().nr_running() > 1 {
            continue;
        }
        let run = wc.wrapping_sub(ffi::last_enqueued(curr));
        if run < ROTATION_THRESHOLD_NS {
            continue;
        }
        if run > max_run {
            max_run = run;
            dst = Some(cpu);
        }
    }
    let Some(dst) = dst else {
        return;
    };
    let locked = ffi::DoubleLocked::lock(src, dst, migration);
    let (src_curr, dst_curr) = (locked.src().curr(), locked.dst().curr());
    let rotation = if ffi::fair(dst_curr)
        && !src.active_balance()
        && !dst.active_balance()
        && src_curr.cpus_ptr().test(dst.id())
        && dst_curr.cpus_ptr().test(src.id())
    {
        locked.rotate().ok()
    } else {
        drop(locked);
        None
    };
    if let Some(rotation) = rotation {
        rotation.queue();
    }
}

/// C `_walt_can_migrate_task()`: whether `task` may move to `dst`.
#[inline(always)]
fn can_migrate(task: &Task, dst: Cpu, to_lower: bool, to_higher: bool, force: bool) -> bool {
    let src = Cpu::of_task(task);
    if ffi::delayed(task) {
        return false;
    }
    // Don't detach a task that is under active migration.
    if src.pushes(task) {
        return false;
    }
    if avg::pipeline_in_progress() && ffi::pipeline_low_latency(task) {
        return false;
    }
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if ffi::oem_priority_task(task) || ffi::oem_skip_migration_cpu(Some(task), dst) {
        return false;
    }
    if to_lower {
        if ffi::iowaited(task) && ffi::demand_scaled(task) < ffi::STORAGE_UTIL {
            return false;
        }
        if ffi::boost(task) == ffi::BOOST_STRICT_MAX && ffi::in_group(task) {
            return false;
        }
        if !force && ffi::rtg_status(task) {
            return false;
        }
        if !force && !ffi::fits_max(task, dst) {
            return false;
        }
    } else if !to_higher && !ffi::fits_max(task, dst) && src.nr_big_tasks() < 2 {
        return false;
    }
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if !ffi::oem_can_migrate_task(task, task.cpu() as c_int, dst) {
        return false;
    }
    // Don't detach a task if the destination is halted.
    !dst.halted()
}

/// C `need_active_lb()`: whether the running `task` should be pushed from `src` to `dst`.
fn need_active_lb(task: &Task, dst: Cpu, src: Cpu) -> bool {
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if ffi::oem_priority_task(task) || !ffi::oem_can_migrate_task(task, src.raw(), dst) {
        return false;
    }
    if src.active_balance() {
        return false;
    }
    if src.same_cluster(dst) && src.halted() {
        return true;
    }
    if !higher_capacity(dst, src) {
        return false;
    }
    if !ffi::misfit(task) {
        return false;
    }
    if !src.min_cluster() && !ffi::fits_max(task, dst) {
        return false;
    }
    !ffi::reject_partialhalt(task, dst)
}

/// One scan of `walt_lb_pull_tasks()`: the best of the first eligible tasks that do not run.
fn choose<'r>(
    tasks: &mut dyn Iterator<Item = ffi::Candidate<'r>>,
    dst: Cpu,
    to_lower: bool,
    to_higher: bool,
    force: bool,
) -> Option<ffi::Candidate<'r>> {
    let mut pull_me: Option<ffi::Candidate<'r>> = None;
    let mut visited = 0u32;
    for task in tasks {
        if !task.cpus_ptr().test(dst.id()) {
            continue;
        }
        if ffi::candidate_on_cpu(&task) {
            continue;
        }
        if !can_migrate(&task, dst, to_lower, to_higher, force) {
            continue;
        }
        pull_me = match pull_me {
            None => Some(task),
            Some(best) if to_lower && ffi::util(&task) < ffi::util(&best) => Some(task),
            Some(best) if !to_lower && ffi::util(&task) > ffi::util(&best) => Some(task),
            best => best,
        };
        visited += 1;
        if visited > VISIT_LIMIT {
            break;
        }
    }
    pull_me
}

/// C `walt_lb_pull_tasks()`: pulls one task from `src` to `dst`, or starts an active balance
/// of `src`'s running task. Returns 1 and the task when it pulled one.
fn pull_tasks(dst: Cpu, src: Cpu) -> (c_int, Option<Traced>) {
    assert!(src.id() != dst.id());
    let to_lower = higher_capacity(src, dst);
    let to_higher = higher_capacity(dst, src);
    let mut locked = src.lock();
    for force in [false, true] {
        match locked.select(dst, |tasks| choose(tasks, dst, to_lower, to_higher, force)) {
            Ok(picked) => {
                return match picked.state() {
                    State::Queued(task) => (1, Some(task.move_to())),
                    // The scan skips running tasks.
                    State::Running(task) => {
                        drop(task);
                        (0, None)
                    }
                };
            }
            Err(guard) => locked = guard,
        }
    }
    // The running task, if it is a misfit that may be pushed; any other running task ends the
    // scan.
    let picked = locked.select(dst, |tasks| {
        for task in tasks {
            if avg::pipeline_in_progress() && ffi::pipeline_low_latency(&task) {
                continue;
            }
            if !ffi::candidate_on_cpu(&task) {
                continue;
            }
            if !task.cpus_ptr().test(dst.id())
                || ffi::delayed(&task)
                || !need_active_lb(&task, dst, src)
            {
                return None;
            }
            #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
            if ffi::oem_skip_migration_cpu(Some(&task), dst) {
                continue;
            }
            return Some(task);
        }
        None
    });
    let Ok(picked) = picked else {
        return (0, None);
    };
    let State::Running(task) = picked.state() else {
        return (0, None);
    };
    let Ok((src_rq, push)) = task.push() else {
        return (0, None);
    };
    dst.mark_reserved();
    // The lock must be dropped before waking the stopper.
    drop(src_rq);
    // Our own active balance callback, so that the pushed task really lands on dst.
    push.trace(src, dst);
    if !push.stop() {
        dst.clear_reserved();
    }
    // No task was pulled here.
    (0, None)
}

/// The scheduler tick's misfit balance (C `walt_lb_tick()`).
pub(crate) fn tick(tick: &Tick<'_>) {
    let prev = tick.cpu();
    let task = tick.curr();
    let mut storage_balance = false;
    if avg::quiet() {
        return;
    }
    if boost::boost_type() == ffi::STORAGE_BOOST {
        if prev.raw() == 0 {
            let migration = Migration::lock();
            storage_balance = crate::storage_lb::move_storage_load(tick.rq(), &migration);
            drop(migration);
        } else if ffi::high_irq_cpus().test(prev.id()) {
            return;
        }
    }
    if !ffi::fair(task) {
        return;
    }
    if prev.misfit_task_load() == 0 || storage_balance {
        return;
    }
    if !ffi::running(task) || task.nr_cpus_allowed() == 1 {
        return;
    }
    let migration = Migration::lock();
    if ffi::rotation_enabled() {
        check_for_rotation(prev, &migration);
        return;
    }
    let rcu = rcu::read_lock();
    let new_cpu = ffi::energy_efficient_cpu(task, prev, &rcu);
    drop(rcu);
    // C uses a CPU that is not negative as an index.
    let Some(new) = Cpu::from_raw(new_cpu) else {
        return;
    };
    // Prevent an active migration to a busy CPU or one of the same or lower capacity.
    if !new.idle() {
        return;
    }
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if !ffi::oem_can_migrate_task(task, prev.raw(), new) {
        return;
    }
    if !higher_capacity(new, prev) {
        return;
    }
    if !prev.min_cluster() && !ffi::fits_max(task, new) {
        return;
    }
    let locked = prev.lock_raw(&migration);
    // Confirm that the task still runs.
    if !ffi::running(task) {
        return;
    }
    let Ok((locked, push)) = locked.push_curr(new) else {
        return;
    };
    drop(locked);
    new.mark_reserved();
    drop(migration);
    push.trace(prev, new);
    if !push.stop() {
        new.clear_reserved();
    } else {
        new.wake_if_idle();
    }
}

/// C `walt_balance_rt()`: pulls a pushable realtime task here while the runqueue is unpinned.
#[inline(never)]
fn balance_rt(this_rq: &mut Unpinned<'_>) -> bool {
    let this = Cpu::of_rq(this_rq.rq());
    // Can't help if this CPU has a runnable realtime task.
    if ffi::rt_runnable(this_rq.rq()) {
        return false;
    }
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if ffi::oem_skip_migration_cpu(None, this) {
        return false;
    }
    // Check if any CPU has a pushable realtime task.
    let src = crate::ffi::possible_cpus()
        .map(Cpu::new)
        .find(|cpu| cpu.has_pushable());
    let Some(src) = src.filter(|src| src.id() != this.id()) else {
        return false;
    };
    let balance = this_rq.lock_balance(src);
    // The lock was dropped, so check again.
    if ffi::rt_runnable(balance.this()) {
        return false;
    }
    let src = balance.src_cpu();
    let (this_clock, src_clock) = (this.clock(), src.clock());
    balance.pull(|task, this_locked| {
        #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
        if ffi::oem_skip_balance_task(task, src, this_locked) {
            return false;
        }
        #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
        let _ = this_locked;
        if !task.cpus_ptr().test(this.id()) {
            return false;
        }
        // rq->clock was updated recently in the __schedule() -> pick_next_task() path; time
        // lost in grabbing the runqueue locks will likely be corrected through the max.
        let wallclock = this_clock.max(src_clock);
        let wake = ffi::last_wake(task);
        !(wallclock > wake && wallclock - wake < RT_PULL_THRESHOLD_NS)
    })
}

/// C `should_help_min_cap()`.
fn should_help_min_cap(this: Cpu) -> bool {
    if !ffi::force_lb_enabled() || this.min_cluster() {
        return false;
    }
    ffi::cpu_array(0, 0)
        .iter()
        .filter_map(Cpu::of)
        .any(|cpu| cpu.nr_big_tasks() != 0)
}

/// C `walt_newidle_balance()`: balances `this_rq`, locked and pinned by the scheduler, before
/// its CPU goes idle.
pub(crate) fn newidle_balance<'a>(
    this_rq: Pinned<'a>,
    pulled_task: &mut c_int,
    done: &mut c_int,
    force_overload: bool,
) -> Pinned<'a> {
    let this = Cpu::of_rq(this_rq.rq());
    let mut busy: Option<Cpu> = None;
    let enough_idle = ffi::avg_idle(this_rq.rq()) > NEWIDLE_BALANCE_THRESHOLD;
    let mut help_min_cap = false;
    let mut has_misfit = false;
    let mut pulled: Option<Traced> = None;
    if avg::disabled() || avg::quiet() {
        return this_rq;
    }
    // Newly idle load balance is completely handled here, so set done to skip the load
    // balance by the caller.
    *done = 1;
    *pulled_task = 0;
    // This CPU is about to enter idle, so clear the misfit load and mark the idle stamp.
    ffi::clear_misfit(this_rq.rq());
    ffi::set_idle_stamp(this_rq.rq(), this_rq.rq().clock());
    if !this.active() || this.halted() || this.reserved() {
        return this_rq;
    }
    // A CPU entering idle with high interrupt load pulls no task.
    if this.high_irqload() {
        return this_rq;
    }
    let mut unpinned = this_rq.unpin();
    // The runqueue lock is dropped during the realtime balance: bail out early if any task
    // is queued here.
    let relocked = if balance_rt(&mut unpinned) || unpinned.rq().nr_running() != 0 {
        unpinned
    } else if (!force_overload && !unpinned.rq().rd().overloaded())
        || (ffi::nr_iowait(unpinned.rq()) != 0 && !enough_idle)
    {
        let this_rq = unpinned.repin();
        trace_newidle(
            &this_rq,
            busy,
            *pulled_task,
            help_min_cap,
            enough_idle,
            pulled,
        );
        return this_rq;
    } else {
        help_min_cap = should_help_min_cap(this);
        let unlocked = unpinned.unlock();
        let oem = {
            #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
            {
                ffi::oem_newidle_balance(&unlocked)
            }
            #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
            {
                false
            }
        };
        if oem {
            *pulled_task = 1;
            busy = None;
        } else {
            // The lock is dropped, so tasks can be queued here remotely: keep checking
            // nr_running and bail out.
            let found = busiest::search(
                this,
                enough_idle,
                &mut has_misfit,
                &mut busy,
                unlocked.read_side(),
            );
            if found {
                if let Some(src) = busy {
                    // Sanity checks before attempting the pull.
                    if unlocked.rq().nr_running() == 0 && src.id() != this.id() {
                        (*pulled_task, pulled) = pull_tasks(this, src);
                    }
                }
            }
        }
        unlocked.lock()
    };
    let rq = relocked.rq();
    if rq.cfs_nr_running() != 0 && *pulled_task == 0 {
        *pulled_task = 1;
    }
    // Is there a task of a higher priority class?
    if rq.nr_running() != rq.cfs_nr_running() {
        *pulled_task = -1;
    }
    // Reset the idle stamp if a task was pulled.
    if *pulled_task != 0 {
        ffi::set_idle_stamp(rq, 0);
    }
    let this_rq = relocked.repin();
    trace_newidle(
        &this_rq,
        busy,
        *pulled_task,
        help_min_cap,
        enough_idle,
        pulled,
    );
    this_rq
}

fn trace_newidle(
    this_rq: &Pinned<'_>,
    busy: Option<Cpu>,
    pulled: c_int,
    help_min_cap: bool,
    enough_idle: bool,
    task: Option<Traced>,
) {
    let busy = busy.map_or(-1, Cpu::raw);
    ffi::trace_newidle_balance(this_rq, busy, pulled, help_min_cap, enough_idle, task);
}

/// C `walt_sched_newidle_balance()`.
pub(crate) fn sched_newidle_balance<'a>(
    this_rq: Pinned<'a>,
    pulled_task: &mut c_int,
    done: &mut c_int,
) -> Pinned<'a> {
    // A task is waiting to run: no need to search for one, it is enqueued when switching to
    // idle. C means to set done to 0 here, so that newidle_balance() updates this runqueue's
    // misfit status, but it assigns the pointer variable: done keeps the caller's 0.
    if avg::disabled() || avg::quiet() {
        return this_rq;
    }
    if ffi::ttwu_pending(this_rq.rq()) {
        return this_rq;
    }
    newidle_balance(this_rq, pulled_task, done, false)
}

/// Decides only whether a nohz balance kick is needed: the first CPU of nohz.idle comes out of
/// idle and balances for every CPU, and only one kick is possible.
#[lunar::hook(android_rvh_sched_nohz_balancer_kick)]
pub(crate) fn sched_nohz_balancer_kick(_data: &(), rq: &Rq, flags: &mut c_uint, done: &mut c_int) {
    if avg::disabled() || avg::quiet() {
        return;
    }
    *done = 1;
    // The tick path migrates misfit tasks, so check for nr_running >= 2 here.
    if rq.nr_running() >= 2 && Cpu::of_rq(rq).overutilized() {
        *flags = ffi::NOHZ_KICK_MASK;
        ffi::trace_nohz_balance_kick(rq);
    }
}

/// Refuses the fair class load balancer's migrations that WALT forbids.
#[lunar::hook(android_rvh_can_migrate_task)]
pub(crate) fn can_migrate_task(_data: &(), task: &Task, dst_cpu: c_int, allowed: &mut c_int) {
    if avg::disabled() || avg::quiet() {
        return;
    }
    // C uses the destination as an index.
    let Some(dst) = Cpu::from_raw(dst_cpu) else {
        return;
    };
    let src = Cpu::of_task(task);
    let to_lower = higher_capacity(src, dst);
    let to_higher = higher_capacity(dst, src);
    if can_migrate(task, dst, to_lower, to_higher, true) {
        return;
    }
    *allowed = 0;
}

/// C `sched_walt_oscillate()`: pushes the running task of `busy_cpu` to the next CPU of the
/// largest cluster.
pub(crate) fn oscillate(busy_cpu: c_uint) {
    let mut task: Option<Traced> = None;
    let mut dst_cpu: c_int = -1;
    let mut src_cpu: c_int = -1;
    let mut reason: c_int = 0;
    if avg::quiet() {
        return;
    }
    'fail: {
        if !ffi::should_oscillate(busy_cpu, &mut reason) {
            break 'fail;
        }
        src_cpu = busy_cpu as c_int;
        dst_cpu = (busy_cpu as c_int).wrapping_add(1);
        let largest = ffi::cpu_array(0, ffi::clusters().wrapping_sub(1) as usize);
        if largest.last().is_some_and(|last| dst_cpu > i32::from(last)) {
            dst_cpu = largest.first().map_or(dst_cpu, i32::from);
        }
        // C indexes cpu_rq() with both, which should_oscillate() and the largest cluster bound.
        let (Some(src), Some(dst)) = (Cpu::from_raw(src_cpu), Cpu::from_raw(dst_cpu)) else {
            break 'fail;
        };
        let locked = src.lock();
        let curr = locked.curr();
        task = Some(Traced::new(curr));
        if !ffi::running(curr) {
            reason = 100;
            break 'fail;
        }
        if !curr.cpus_ptr().test(dst.id()) {
            reason = 103;
            break 'fail;
        }
        let Ok((locked, push)) = locked.push_curr(dst) else {
            reason = 101;
            break 'fail;
        };
        dst.mark_reserved();
        // The lock must be dropped before waking the stopper.
        drop(locked);
        // Our own active balance callback, so that the pushed task really lands on dst.
        ffi::set_oscillate_cpu(src_cpu);
        if !push.stop() {
            reason = 102;
            dst.clear_reserved();
            break 'fail;
        }
        dst.wake_if_idle();
        // Called from the FAST interrupt that starts the oscillation: take the irqtime start
        // as the timestamp instead of reading the clock.
        ffi::stamp_oscillation();
        ffi::trace_oscillate(task, src_cpu, dst_cpu, reason);
        return;
    }
    ffi::set_oscillate_cpu(-1);
    ffi::trace_oscillate(task, src_cpu, dst_cpu, reason);
}

#[lunar::export(c_header)]
fn sched_walt_oscillate(busy_cpu: c_uint) {
    oscillate(busy_cpu);
}

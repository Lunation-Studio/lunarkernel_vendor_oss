// SPDX-License-Identifier: GPL-2.0-only

//! RT task placement: the energy-aware choice of an RT task's CPU behind the
//! `select_task_rq_rt` and `find_lowest_rq` hooks, and the check that BUGs on an RT task that
//! runs too long.
#![deny(unsafe_code)]
use core::sync::atomic::Ordering::Relaxed;
use lunar::{
    cpu::{
        PossibleCpu,
        Slot, //
    },
    cpumask::{
        CpuId,
        Cpumask,
        StackCpumask, //
    },
    ffi::c_int,
    prelude::*,
    sched::Rq,
    sync::{
        rcu,
        StaticMutex, //
    },
    sysctl::Request,
    task::Task,
    vendor_hook::Registration, //
};

use crate::ffi::{
    avg,
    boost,
    halt,
    rt::{
        self as ffi,
        Cpu,
        RtTask, //
    }, //
};

/// C `enum rt_fastpaths`: how the placement hooks chose, for their trace events.
const NONE: c_int = 0;
const NON_WAKEUP: c_int = 1;
const SYNC_WAKEUP: c_int = 2;
const CLUSTER_PACKING_FASTPATH: c_int = 3;

/// The probes of the long-running RT task check, attached on the first write of its sysctl and
/// kept for good (C `long_running_rt_task_trace_rgstrd`).
struct Probes {
    registered: bool,
    switch: Option<Registration<sched_switch::Hook>>,
    tick: Option<Registration<scheduler_tick::Hook>>,
}

/// The proc handler's mutex (C `static DEFINE_MUTEX(mutex)`) and the probes it guards.
static PROBES: StaticMutex<Probes> = StaticMutex::new(Probes {
    registered: false,
    switch: None,
    tick: None,
});

/// The data of both probes, which need none (C NULL).
static PROBE: () = ();

/// The packing CPU that the placement hooks use when one of the first fit (C's loop from the
/// packing candidate up to `WALT_NR_CPUS`): in the task's reduce mask and affinity, active, not
/// halted and with at most `max_rt` RT tasks running.
fn packing_target(task: RtTask<'_>, start: c_int, max_rt: u32) -> Option<c_int> {
    let mut packing_cpu = start;
    while packing_cpu < ffi::WALT_NR_CPUS {
        let id = packing_cpu as u32;
        if ffi::test(task.reduce_mask(), id) && ffi::test(task.task().cpus_ptr(), id) {
            if let Some(cpu) = Cpu::active(packing_cpu) {
                if !cpu.halted() && cpu.rt_nr_running() <= max_rt {
                    return Some(packing_cpu);
                }
            }
        }
        packing_cpu = packing_cpu.wrapping_add(1);
    }
    None
}

/// Stores the CPU that a hook chose into its output, which holds `old` (C stores it as it goes;
/// the output is the caller's local, which nothing else reads meanwhile). The output only takes
/// a possible CPU: the OEM unhalted choice is the one value that could be another CPU below
/// nr_cpu_ids, on a system whose possible mask has gaps, and it is then not stored.
fn store(slot: &mut Slot, old: c_int, cpu: c_int) {
    if cpu == old {
        return;
    }
    if let Some(cpu) = PossibleCpu::new(cpu as u32) {
        slot.set(cpu);
    }
}

/// C `walt_rt_energy_aware_wake_cpu()`: the CPU of `lowest_mask` for the RT task `task`, as
/// `best_cpu` updated from its value on entry; the caller passes -1 or a CPU it chose already.
///
/// Prefers, cluster by cluster in the boost order, a CPU that is not running a latency
/// sensitive task, then the least utilized one, then the task's previous CPU, then the one in
/// the shallowest idle state, then the one with the least cumulative demand.
pub(crate) fn energy_aware_wake_cpu(
    task: &Task,
    lowest_mask: &Cpumask,
    ret: c_int,
    mut best_cpu: c_int,
) -> c_int {
    let task = RtTask::new(task);
    let mut best_cpu_util = usize::MAX;
    let mut best_cpu_util_cum = usize::MAX;
    let tutil = task.util();
    let mut best_idle_exit_latency = u32::MAX;
    let boost_on_big = ffi::rt_boost_on_big();
    let clusters = ffi::clusters();
    let mut order_index: c_int = if boost_on_big && clusters > 1 { 1 } else { 0 };
    let mut end_index: c_int = 0;
    let mut best_cpu_lt = true;
    let mut prefer_cpus = StackCpumask::new_zero();
    let mut prefer_cpu: c_int = -1;
    let mut relaxed = false;
    let oem = cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS);

    if oem {
        relaxed = task.oem_range(&mut order_index, &mut end_index, clusters);
    }
    // No targets found.
    if ret == 0 {
        return best_cpu;
    }
    if boost::disabled() {
        return best_cpu;
    }

    let rcu = rcu::read_lock();
    if oem {
        task.oem_prefer_clusters(&mut prefer_cpus, &mut order_index, &mut end_index);
    }
    if ffi::silver_rt_spread() && order_index == 0 {
        end_index = 1;
    }
    if oem {
        task.oem_trace_range(&mut order_index, &mut end_index);
    }

    for cluster in 0..clusters {
        for cpu in ffi::cluster_cpus(lowest_mask, order_index, cluster) {
            ffi::trace_cpu_util(cpu, lowest_mask);

            if !cpu.is_active() {
                continue;
            }
            if cpu.halted() {
                continue;
            }
            if oem && prefer_cpu < 0 && ffi::test(&prefer_cpus, cpu.id() as u32) {
                prefer_cpu = cpu.id();
            }
            if cpu.high_irqload() {
                continue;
            }
            // C passes the unsigned long task utilization as the int delta.
            if !relaxed && cpu.overutilized(tutil as c_int) {
                continue;
            }
            if oem && task.oem_skip(cpu.id()) {
                continue;
            }

            let util = cpu.util();
            let mut lt = cpu.curr_low_latency(&rcu) || cpu.nr_rtg_high_prio() != 0;
            if oem {
                lt |= cpu.curr_latency_sensitive(&rcu);
            }

            // When the best is suitable and the current is not, skip it.
            if lt && !best_cpu_lt {
                continue;
            }
            // Either both are suitable or unsuitable, load takes precedence.
            if !(best_cpu_lt ^ lt) && util > best_cpu_util {
                continue;
            }
            // If the previous CPU has the same load, keep it as best_cpu.
            if best_cpu_util == util && best_cpu == task.task().cpu() as c_int {
                continue;
            }

            // If the candidate CPU is the previous CPU, select it. Otherwise, if its load is
            // the same as best_cpu's and it is in a shallower C-state, select it. If all these
            // conditions are the same, select the CPU with the least cumulative window demand.
            let cpu_idle_exit_latency = cpu.idle_exit_latency(&rcu);
            let util_cum = cpu.util_cum();
            if cpu.id() != task.task().cpu() as c_int && best_cpu_util == util {
                if best_idle_exit_latency < cpu_idle_exit_latency {
                    continue;
                }
                if best_idle_exit_latency == cpu_idle_exit_latency && best_cpu_util_cum < util_cum {
                    continue;
                }
            }

            best_idle_exit_latency = cpu_idle_exit_latency;
            best_cpu_util_cum = util_cum;
            best_cpu_util = util;
            best_cpu = cpu.id();
            best_cpu_lt = lt;
            if oem && ffi::test(&prefer_cpus, cpu.id() as u32) {
                prefer_cpu = cpu.id();
            }
        }
        if cluster < end_index && (best_cpu == -1 || !ffi::available_idle(best_cpu)) {
            continue;
        }
        if best_cpu != -1 && (!oem || best_cpu == prefer_cpu || prefer_cpus.empty()) {
            break;
        }
    }
    drop(rcu);

    // Keep the first active preferred CPU even if later filters reject it.
    if prefer_cpu != -1 {
        best_cpu = prefer_cpu;
    }
    best_cpu
}

/// C `walt_should_honor_rt_sync()`: honours the sync flag whether the waker is CFS or RT.
fn should_honor_rt_sync(cpu: Cpu, task: RtTask<'_>, sync: bool) -> bool {
    sync && task.prio() <= cpu.rt_next_prio() && cpu.rt_nr_running() <= 2
}

/// C `walt_rt_init()`: registers the placement hooks.
pub(crate) fn init() {
    // C defined the proc handler's mutex statically; walt.c calls this before it registers
    // the sysctls. A second call keeps the initialized mutex.
    let _ = PROBES.init(c"mutex");
    // C allocated walt_local_cpu_mask here, per possible CPU, with zalloc_cpumask_var_node():
    // arm64 GKI has no CPUMASK_OFFSTACK, so each was a zeroed per-CPU mask whose allocation
    // could not fail; the mask is now a static per-CPU mask.
    ffi::register_hooks();
}

/// `/proc/sys/walt/sched_long_running_rt_task_ms`: the runtime above which an RT task BUGs; 0
/// turns the check off and values from 1 to 799 become 800. The first write attaches the
/// probes, which stay.
pub(crate) fn sched_long_running_rt_task_ms_handler(request: &mut Request<'_>) -> Result {
    let mut probes = PROBES.lock()?;
    let ret = request.parse();
    let ms = ffi::long_running_ms();
    if ms > 0 && ms < 800 {
        ffi::set_long_running_ms(800);
    }
    if request.is_write() && !probes.registered {
        probes.switch = sched_switch::register(&PROBE).ok();
        probes.tick = scheduler_tick::register(&PROBE).ok();
        probes.registered = true;
    }
    drop(probes);
    ret
}

/// Notes when this CPU switches to a FIFO task (C `rt_task_arrival_marker()`).
#[lunar::hook(sched_switch)]
fn sched_switch(_data: &(), _preempt: bool, _prev: &Task, next: &Task, _prev_state: u32) {
    let cpu = Cpu::this();
    let arrival = if ffi::fifo(next) && !cpu.is_stop(next) {
        ffi::clock_task()
    } else {
        0
    };
    cpu.arrival().store(arrival, Relaxed);
}

/// BUGs when this CPU's FIFO task has run longer than the sysctl allows (C
/// `long_running_rt_task_notifier()`).
#[lunar::hook(android_vh_scheduler_tick)]
fn scheduler_tick(_data: &(), rq: &Rq) {
    let cpu = Cpu::this();
    let ms = ffi::long_running_ms();
    if ms == 0 {
        return;
    }
    let arrival = cpu.arrival();
    let arrived = arrival.load(Relaxed);
    if arrived == 0 {
        return;
    }
    let rcu = rcu::read_lock();
    let curr = rq.curr(&rcu);
    if !ffi::fifo(curr) {
        // The policy of the current task may have changed after the arrival time stamp was
        // noted at the switch to the RT task. Reset the stamp to avoid false positives.
        arrival.store(0, Relaxed);
        return;
    }
    // Called from the main tick, so the rq task clock was updated very recently. Use it
    // directly instead of update_rq_clock_task() to avoid warnings.
    if ffi::tick_clock_task(rq).wrapping_sub(arrived)
        > u64::from(ms.wrapping_mul(ffi::MSEC_TO_NSEC))
    {
        ffi::long_running_report(rq, curr, cpu);
    }
}

/// Picks the CPU of a waking or forking RT task (C `walt_select_task_rq_rt()`).
#[lunar::hook(android_rvh_select_task_rq_rt)]
pub(crate) fn select_task_rq_rt(
    _data: &(),
    task: &Task,
    cpu: c_int,
    sd_flag: c_int,
    wake_flags: c_int,
    new_cpu: &mut Slot,
) {
    if boost::disabled() || avg::quiet() {
        return;
    }
    let old = new_cpu.raw();
    let mut chosen = old;
    let sync = wake_flags & ffi::WF_SYNC != 0;
    let mut lowest_mask = None;
    let mut fastpath = NONE;
    let mut game_cpus = StackCpumask::new_zero();
    let mut prefer_cpus = StackCpumask::new_zero();
    let oem = cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS);
    let rt = RtTask::new(task);

    'out: {
        // For anything but wake ups, just return the task's CPU.
        if sd_flag != ffi::SD_BALANCE_WAKE && sd_flag != ffi::SD_BALANCE_FORK {
            fastpath = NON_WAKEUP;
            break 'out;
        }

        let this = Cpu::this();
        let this_cpu = this.id();
        let mut game_skip = false;
        if oem {
            game_skip = rt.oem_excluded(&mut game_cpus);
        }

        // Respect the sync flag as long as the task can run on this CPU.
        if ffi::sync_hint()
            && Cpu::active(this_cpu).is_some()
            && !this.halted()
            && ffi::test(task.cpus_ptr(), this_cpu as u32)
            && ffi::test(rt.reduce_mask(), this_cpu as u32)
            && should_honor_rt_sync(this, rt, sync)
            && (!oem || rt.oem_sync_cpu(this_cpu))
            && !(oem && rt.oem_sync_rejected(this_cpu))
        {
            fastpath = SYNC_WAKEUP;
            chosen = this_cpu;
            break 'out;
        }

        // The previous CPU as back up.
        chosen = cpu;
        let rcu = rcu::read_lock();

        // If the current task on the task's runqueue is a softirq task, it may run without
        // preemption for a time that is ill-suited for a waiting RT task. Therefore, try to
        // wake this RT task on another runqueue. Otherwise, just let it ride on the affined
        // runqueue and the post-schedule router will push the preempted task away. This test
        // is optimistic; if it is wrong, the load balancer will have to sort it out.
        //
        // The capacity of the CPU is taken into account to ensure it fits the requirement of
        // the task, which only matters on heterogeneous systems like big.LITTLE.
        let may_not_preempt = ffi::busy_with_softirqs(cpu);

        let local = this.local_mask();
        lowest_mask = Some(local);

        // On an asymmetric system, consider the different capacities of the CPUs when
        // searching for the lowest mask.
        let ret = rt.find_fitness(local, &rcu);

        let packing_cpu = rt.packing_cpu();
        // Let the placement hook handle a missing candidate.
        if (!oem || !rt.oem_skip(packing_cpu)) && packing_cpu >= 0 {
            if let Some(packing_cpu) = packing_target(rt, packing_cpu, 1) {
                fastpath = CLUSTER_PACKING_FASTPATH;
                chosen = packing_cpu;
                drop(rcu);
                break 'out;
            }
        }

        let mut lowest_mask_reduced = StackCpumask::new_zero();
        lowest_mask_reduced.and(local, rt.reduce_mask());
        if game_skip {
            lowest_mask_reduced.andnot_with(&game_cpus);
            ffi::clear_cpus(local, &game_cpus);
        }

        let mut target = -1;
        if !lowest_mask_reduced.empty() {
            target = energy_aware_wake_cpu(task, &lowest_mask_reduced, ret, target);
        }
        if target == -1 {
            target = energy_aware_wake_cpu(task, local, ret, target);
        }

        // If the CPU is non-preemptible, prefer a remote CPU even if it runs a higher priority
        // task. Otherwise, do not bother moving the task if the destination CPU does not run a
        // lower priority task.
        if target != -1 {
            if let Some(dest) = PossibleCpu::new(target as u32) {
                if may_not_preempt || rt.prio() < Cpu::of(dest).rt_prio() {
                    chosen = target;
                }
            }
        }
        // If the back up or chosen CPU is halted, pick something else.
        if ffi::halted(chosen) {
            if oem {
                let target = rt.oem_unhalted();
                if CpuId::from_i32(target).is_some() {
                    chosen = target;
                    drop(rcu);
                    break 'out;
                }
            }
            let mut non_halted = StackCpumask::new_zero();
            non_halted.andnot(task.cpus_ptr(), halt::halted());
            if game_skip {
                non_halted.andnot_with(&game_cpus);
            }
            if let Some(target) = non_halted.first() {
                chosen = i32::from(target);
            }
        }
        drop(rcu);
    }

    store(new_cpu, old, chosen);
    if oem {
        rt.oem_trace_preferred(&mut prefer_cpus);
    }
    ffi::trace_select(task, fastpath, chosen, lowest_mask.map(|mask| &**mask));
}

/// Picks the lowest priority CPU for an RT task to push to (C `walt_rt_find_lowest_rq()`).
#[lunar::hook(android_rvh_find_lowest_rq)]
pub(crate) fn find_lowest_rq(
    _data: &(),
    sched_ctx: &Task,
    _exec_ctx: Option<&Task>,
    lowest_mask: &mut Cpumask,
    ret: c_int,
    best_cpu: &mut Slot,
) {
    if boost::disabled() {
        return;
    }
    let mut fastpath = 0;
    let mut game_cpus = StackCpumask::new_zero();
    let oem = cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS);
    let rt = RtTask::new(sched_ctx);
    let game_skip = oem && rt.oem_excluded(&mut game_cpus);
    if avg::quiet() {
        return;
    }
    let old = best_cpu.raw();
    let mut best = old;

    'out: {
        let packing_cpu = rt.packing_cpu();
        if packing_cpu >= 0 {
            if let Some(packing_cpu) = packing_target(rt, packing_cpu, 2) {
                fastpath = CLUSTER_PACKING_FASTPATH;
                best = packing_cpu;
                break 'out;
            }
        }

        let mut lowest_mask_reduced = StackCpumask::new_zero();
        lowest_mask_reduced.and(lowest_mask, rt.reduce_mask());
        if game_skip {
            lowest_mask_reduced.andnot_with(&game_cpus);
            lowest_mask.andnot_with(&game_cpus);
        }

        if !lowest_mask_reduced.empty() {
            best = energy_aware_wake_cpu(sched_ctx, &lowest_mask_reduced, ret, best);
        }
        if best == -1 {
            best = energy_aware_wake_cpu(sched_ctx, lowest_mask, ret, best);
        }

        // WALT found no CPU that is not halted. Make find_lowest_rq() avoid the halted CPUs
        // from here on while it makes its own best effort to find a good CPU.
        if best == -1 {
            lowest_mask.andnot_with(halt::halted());
        }
    }

    store(best_cpu, old, best);
    ffi::trace_find_lowest(sched_ctx, fastpath, best, lowest_mask);
}

// SPDX-License-Identifier: GPL-2.0-only

//! CFS task placement: the energy-aware choice of a waking fair task's CPU behind the
//! `select_task_rq_fair` hook, with its fast paths, the cluster range of the search and the fit
//! checks that walt.h shares.
#![deny(unsafe_code)]
use lunar::{
    cpu::{
        PossibleCpu,
        Slot, //
    },
    ffi::{
        c_int,
        c_long,
        c_ulong, //
    },
    sync::rcu,
    task::Task, //
};

use crate::ffi::{
    avg,
    boost,
    cfs::{
        self as ffi,
        Mask,
        TaskUtilTrace,
        Wts, //
    },
    fixup,
    lb::{
        self,
        Cpu,
        ReadSide, //
    },
    rt, //
};
use crate::policy;

pub(crate) mod energy;
mod target;

/// C `enum fastpaths`: how the placement chose, for its trace event.
const NONE: c_int = 0;
const SYNC_WAKEUP: c_int = 1;
const PREV_CPU_FASTPATH: c_int = 2;
const CLUSTER_PACKING_FASTPATH: c_int = 3;
const PIPELINE_FASTPATH: c_int = 4;
const GAME_FASTPATH: c_int = 5;
const YIELD_FASTPATH: c_int = 6;
const ASSI_FASTPATH: c_int = 7;
const GAME_EXCLUSIVE_FASTPATH: c_int = 8;

/// A placement policy chose the CPU.
const POLICY: c_int = 9;

/// C `MIN_UTIL_FOR_ENERGY_EVAL`.
const MIN_UTIL_FOR_ENERGY_EVAL: usize = 52;

/// Whether the OEM hooks are built in.
const OEM: bool = cfg!(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS);

/// C `struct find_best_target_env`, without its `is_rtg`, which nothing read.
struct Env {
    need_idle: c_int,
    fastpath: c_int,
    start_cpu: c_int,
    order_index: c_int,
    end_index: c_int,
    strict_max: bool,
    skip_cpu: c_int,
    /// The previous window's busy time of each CPU that the search visited.
    prs: [u64; ffi::WALT_NR_CPUS as usize],
    prefer_cpus: Mask,
    /// `uclamp_task_util(p)` as the search computed it, which the placement policy gets.
    min_util: usize,
}

impl Env {
    /// C `struct find_best_target_env fbt_env = {0}`.
    fn new() -> Self {
        Self {
            need_idle: 0,
            fastpath: NONE,
            start_cpu: 0,
            order_index: 0,
            end_index: 0,
            strict_max: false,
            skip_cpu: 0,
            prs: [0; ffi::WALT_NR_CPUS as usize],
            prefer_cpus: Mask::new(),
            min_util: 0,
        }
    }
}

/// The CPU of a C CPU number when it is possible. C reads another CPU's per-CPU data for any
/// other number, or traps past `CONFIG_NR_CPUS`; no caller passes one.
#[inline(always)]
fn possible(cpu: c_int) -> Option<Cpu> {
    Cpu::from_raw(cpu)
}

/// C `check_for_higher_capacity(cpu1, cpu2)`; false unless both CPUs are possible.
#[inline(always)]
fn higher_capacity(cpu1: c_int, cpu2: c_int) -> bool {
    let (Some(first), Some(second)) = (possible(cpu1), possible(cpu2)) else {
        return false;
    };
    if ffi::partly_halted(cpu1) && second.min_cluster() {
        return false;
    }
    if first.min_cluster() && ffi::partly_halted(cpu2) {
        return false;
    }
    first.capacity_orig() > second.capacity_orig()
}

/// C `task_util(p)`.
#[inline(always)]
fn task_util(task: &Task) -> usize {
    lb::util(task)
}

/// C `uclamp_task_util(p)`: `clamp(task_util_est(p), uclamp_min, uclamp_max)` as C's `clamp()`,
/// or the plain estimate without utilization clamping.
#[inline(always)]
fn uclamp_task_util(task: &Task) -> usize {
    let value = task_util(task);
    if !cfg!(CONFIG_UCLAMP_TASK) {
        return value;
    }
    let low = ffi::uclamp_min(task);
    let high = ffi::uclamp_max(task);
    if value >= high {
        high
    } else if value <= low {
        low
    } else {
        value
    }
}

/// C `walt_uclamp_boosted(p)`.
#[inline(always)]
fn uclamp_boosted(task: &Task) -> bool {
    ffi::soc_feat(ffi::UCLAMP_BOOSTED)
        && ffi::uclamp_min(task) > 0
        && task_util(task) > ffi::min_task_util_for_uclamp() as usize
}

/// C `task_rtg_high_prio(p)`: C compares the int priority as unsigned.
#[inline(always)]
fn task_rtg_high_prio(task: &Task) -> bool {
    lb::in_group(task) && ffi::prio(task) as u32 <= ffi::rtg_cfs_boost_prio()
}

/// C `bias_to_this_cpu(p, cpu, start_cpu)`.
#[inline(always)]
fn bias_to_this_cpu(task: &Task, cpu: c_int, start_cpu: c_int) -> bool {
    let mut base_test = ffi::allowed(task, cpu) && ffi::active(cpu);
    let start_cap_test = !higher_capacity(start_cpu, cpu);
    if ffi::soc_feat(ffi::LOW_PRIO_FIT) {
        let max = ffi::cluster_mask(0, lb::clusters().wrapping_sub(1));
        if max.test(cpu) && !max.test(start_cpu) {
            base_test = false;
        }
    }
    base_test && start_cap_test
}

/// C `can_fit_low_prio_task(p, cpu)`: a low-priority task fits a CPU of neither the biggest nor,
/// with three clusters or more, the smallest cluster.
pub(crate) fn can_fit_low_prio_task(task: &Task, cpu: Cpu) -> bool {
    if !lb::in_group(task) {
        return ffi::prio(task) >= 124
            && !cpu.max_cluster()
            && (lb::clusters() < 3 || !cpu.min_cluster());
    }
    if !ffi::soc_feat(ffi::LOW_PRIO_FIT) {
        return false;
    }
    ffi::prio(task) >= 131 && !cpu.max_cluster() && (lb::clusters() < 3 || !cpu.min_cluster())
}

/// C `task_demand_fits(p, dst_cpu)`.
#[inline(always)]
fn task_demand_fits(task: &Task, dst_cpu: c_int) -> bool {
    let Some(dst) = possible(dst_cpu) else {
        return false;
    };
    if dst.max_cluster() {
        return true;
    }
    if can_fit_low_prio_task(task, dst) {
        // A non top-app low priority task fits on gold.
        return true;
    }
    ffi::fits_capacity(task, dst)
}

/// C `cpu_util_without(cpu, p)`: the utilization of `cpu` without the contribution of `task`.
///
/// WALT does not decay idle tasks as PELT does, so a waking task's contribution is not
/// subtracted.
pub(crate) fn cpu_util_without(cpu: Cpu, task: &Task) -> usize {
    if ffi::waking(task) {
        return cpu.cpu_util();
    }
    // The task has no contribution or is new.
    if cpu.raw() as u32 != task.cpu() || ffi::last_update_time(task) == 0 {
        return cpu.cpu_util();
    }
    let walt_cpu_util = cpu.util() as u64;
    // C: unsigned int util = max_t(long, walt_cpu_util - task_util(p), 0).
    let util = (walt_cpu_util.wrapping_sub(task_util(task) as u64) as i64).max(0) as u32;
    // The estimate can exceed the capacity; clamp it as cpu_util() does.
    (util as usize).min(cpu.capacity_orig())
}

/// C `walt_task_skip_min_cpu(p)`.
#[inline(always)]
fn skip_min_cpu(task: &Task) -> bool {
    avg::boost_type() != boost::CONSERVATIVE_BOOST
        && lb::rtg_status(task)
        && (Wts::of(task).unfilter() != 0
            || (avg::pipeline_in_progress() && lb::pipeline_low_latency(task)))
}

/// C `walt_is_many_wakeup(sibling_count_hint)`: C compares the int hint as unsigned.
#[inline(always)]
fn many_wakeup(sibling_count_hint: c_int) -> bool {
    sibling_count_hint as u32 >= ffi::many_wakeup_threshold()
}

/// C `walt_target_ok(target_cpu, order_index)`.
#[inline(always)]
fn target_ok(target_cpu: c_int, order_index: c_int) -> bool {
    if order_index == lb::clusters().wrapping_sub(1) {
        return true;
    }
    let first = ffi::cluster_mask(order_index, 0);
    !(first.weight() == 1 && target_cpu == first.first())
}

/// C `walt_get_indicies()`: the first and last cluster indexes of the search, and whether the
/// energy estimate still decides.
fn indices(
    task: &Task,
    per_task_boost: c_int,
    is_uclamp_boosted: bool,
    energy_eval_needed: &mut bool,
) -> (c_int, c_int) {
    let mut handled = false;
    let mut prefer_cpus = Mask::new();
    let mut order_index: c_int = 0;
    let mut end_index: c_int = 0;

    if lb::clusters() <= 1 {
        return (order_index, end_index);
    }

    if per_task_boost > ffi::BOOST_ON_MID {
        order_index = lb::clusters().wrapping_sub(1);
        *energy_eval_needed = false;
        return (order_index, end_index);
    }

    if OEM {
        ffi::oem_trace_range(
            task,
            &mut order_index,
            &mut end_index,
            energy_eval_needed,
            &mut handled,
        );
    }
    if handled {
        return (order_index, end_index);
    }

    if avg::boost_type() == boost::FULL_THROTTLE_BOOST {
        *energy_eval_needed = false;
        order_index = lb::clusters().wrapping_sub(1);
        end_index = lb::clusters().wrapping_sub(2);
        if ffi::soc_feat(ffi::FT_BOOST_TO_ALL) {
            end_index = 1;
        }
        while end_index >= 0 {
            if task_demand_fits(task, ffi::cluster_mask(order_index, end_index).first()) {
                break;
            }
            end_index = end_index.wrapping_sub(1);
        }
        return (order_index, end_index);
    }

    handled = false;
    if OEM {
        ffi::oem_adjust_range(
            task,
            &mut order_index,
            &mut end_index,
            lb::clusters(),
            &mut handled,
            energy_eval_needed,
        );
    }
    if handled {
        return (order_index, end_index);
    }

    if is_uclamp_boosted
        || per_task_boost != 0
        || ffi::boost_policy(task) == ffi::BOOST_ON_BIG
        || skip_min_cpu(task)
    {
        *energy_eval_needed = false;
        order_index = 1;
        if ffi::soc_feat(ffi::BOOST_TO_NEXT_CLUSTER) {
            end_index = 1;
        }
        if ffi::asymcap_boost() {
            end_index = end_index.wrapping_add(1);
            return (order_index, end_index);
        }
    }

    if OEM {
        ffi::oem_preferred_cpus(task, &mut prefer_cpus);
    }
    while order_index < lb::clusters().wrapping_sub(1) {
        let first = ffi::cluster_mask(order_index, 0);
        if task_demand_fits(task, first.first()) && (!OEM || prefer_cpus.intersects(&first)) {
            break;
        }
        order_index = order_index.wrapping_add(1);
    }

    if order_index == 0
        && task_util(task) >= MIN_UTIL_FOR_ENERGY_EVAL
        && !(task.in_iowait() && lb::in_group(task))
        && !lb::rtg_status(task)
        && !(avg::boost_type() == boost::CONSERVATIVE_BOOST && ffi::sched_boost(task))
        && !ffi::suppress_region2()
    {
        end_index = 1;
    }

    if task.in_iowait() && lb::in_group(task) {
        *energy_eval_needed = false;
    }
    (order_index, end_index)
}

/// C `wake_to_idle(p)`: the waker or the task asks to wake up on an idle CPU.
#[inline(always)]
fn wake_to_idle(task: &Task) -> bool {
    ffi::current_wake_up_idle() || Wts::of(task).wake_up_idle()
}

/// C `select_cpu_same_energy(cpu, best_cpu, prev_cpu)`: whether `cpu` beats `best_cpu`, which
/// costs the same energy.
fn select_cpu_same_energy(cpu: Cpu, best_cpu: c_int, prev_cpu: c_int, rcu: &rcu::Guard) -> bool {
    let new_cpu_is_idle = cpu.idle();
    let best_cpu_is_idle = ffi::idle(best_cpu);

    if higher_capacity(cpu.raw(), best_cpu) {
        return false;
    }
    if higher_capacity(best_cpu, cpu.raw()) {
        return true;
    }

    if best_cpu_is_idle && possible(best_cpu).is_some_and(|best| best.idle_exit_latency(rcu) <= 1) {
        return false;
    }
    if new_cpu_is_idle && cpu.idle_exit_latency(rcu) <= 1 {
        return true;
    }

    if best_cpu_is_idle && !new_cpu_is_idle {
        return false;
    }
    if new_cpu_is_idle && !best_cpu_is_idle {
        return true;
    }

    if best_cpu == prev_cpu {
        return false;
    }
    // Dead as in C: the caller skips the previous CPU.
    if cpu.raw() == prev_cpu {
        return true;
    }

    if best_cpu_is_idle && new_cpu_is_idle {
        return false;
    }

    if possible(best_cpu).is_some_and(|best| best.cpu_util() <= cpu.cpu_util()) {
        return false;
    }
    true
}

/// C `capacity_spare_of(cpu)`, an unsigned int.
#[inline(always)]
fn capacity_spare_of(cpu: c_int) -> u32 {
    possible(cpu).map_or(0, |cpu| {
        cpu.capacity_orig().wrapping_sub(cpu.cpu_util()) as u32
    })
}

/// C `walt_find_energy_efficient_cpu()`: the CPU for the fair task `task` (waking, forked,
/// exec'ing, or misfit at the tick), last on `prev`, or -1 when the root domain has no
/// performance domain.
///
/// The fast paths come first (many wakeups, the OEM exclusive CPU, the pipeline CPU, the
/// yielding task's CPU, the OEM dedicated CPU); then, under the RCU read lock, the sync wakeup,
/// the candidates of the best target search, the placement policies (`policies`: only for the
/// scheduler's placement hook, whose context their contract describes), and the candidate that
/// costs the least energy.
pub(crate) fn find_energy_efficient_cpu(
    task: &Task,
    prev: Cpu,
    mut sync: bool,
    sibling_count_hint: c_int,
    policies: bool,
    side: ReadSide<'_>,
) -> c_int {
    let prev_cpu = prev.raw();
    let rd = possible(ffi::active_cpus().first()).map(|first| ffi::RootDomain::of(first, side));
    let this = ffi::this_cpu();
    let cpu = this.raw();
    let mut best_energy_cpu = prev_cpu;
    let mut candidates = Mask::new();
    let mut env = Env::new();
    let mut need_idle = wake_to_idle(task);
    let mut start_t: u64 = 0;
    let mut delta: c_int = 0;
    let task_boost = lb::boost(task);
    let uclamp_boost = uclamp_boosted(task);
    let mut start_cpu: c_int = 0;
    let mut energy_eval_needed = true;
    let mut output = ffi::energy_output();
    let wts = Wts::of(task);
    let mut force_energy_eval = false;

    if OEM {
        ffi::oem_wake_idle(task, &mut need_idle);
    }
    if many_wakeup(sibling_count_hint)
        && prev_cpu != cpu
        && (!OEM || ffi::oem_prefers(task, prev_cpu))
        && ffi::allowed(task, prev_cpu)
    {
        return prev_cpu;
    }

    if !ffi::cpu_array_built() {
        return prev_cpu;
    }

    'out: {
        let game_cpu = if OEM {
            ffi::oem_exclusive_cpu(task)
        } else {
            -1
        };
        if game_cpu != -1
            && avg::boost_type() != boost::CONSERVATIVE_BOOST
            && ffi::allowed(task, game_cpu)
            && ffi::active(game_cpu)
            && !ffi::halted(game_cpu)
        {
            best_energy_cpu = game_cpu;
            env.fastpath = GAME_EXCLUSIVE_FASTPATH;
            break 'out;
        }

        let mut pipeline_cpu = wts.pipeline_cpu();
        if (!OEM || !ffi::oem_skip_pipeline())
            && avg::pipeline_in_progress()
            && lb::pipeline_low_latency(task)
            && pipeline_cpu != -1
            && ffi::allowed(task, pipeline_cpu)
            && ffi::active(pipeline_cpu)
            && !ffi::halted(pipeline_cpu)
        {
            // The pipeline CPU runs a pipeline task already only when pipeline CPUs were
            // swapped: then the task's previous CPU is a pipeline CPU.
            if possible(pipeline_cpu).is_some_and(|cpu| ffi::curr_pipeline_low_latency(cpu, side)) {
                if OEM {
                    pipeline_cpu = ffi::oem_busy_pipeline_cpu(prev_cpu);
                } else if ffi::pipeline_cpus().test(prev_cpu)
                    && !ffi::curr_pipeline_low_latency(prev, side)
                {
                    pipeline_cpu = prev_cpu;
                } else {
                    for itr_cpu in ffi::pipeline_cpus().cpus() {
                        let Some(itr) = possible(itr_cpu) else {
                            continue;
                        };
                        if itr_cpu != pipeline_cpu && !ffi::curr_pipeline_low_latency(itr, side) {
                            pipeline_cpu = itr_cpu;
                            break;
                        }
                    }
                }
            }
            best_energy_cpu = pipeline_cpu;
            env.fastpath = PIPELINE_FASTPATH;
            break 'out;
        }

        // A task that yields a lot sleeps by its own choice: wake it where it yielded.
        if wts.yield_state() >= ffi::YIELD_THRESHOLD
            && fixup::contiguous_windows() >= ffi::YIELD_WINDOWS
            && prev_cpu != -1
            && ffi::allowed(task, prev_cpu)
            && ffi::active(prev_cpu)
            && !ffi::halted(prev_cpu)
        {
            best_energy_cpu = prev_cpu;
            env.fastpath = YIELD_FASTPATH;
            break 'out;
        }

        let game_cpu = if OEM {
            ffi::oem_dedicated_cpu(task)
        } else {
            -1
        };
        if OEM
            && ffi::oem_dedicated_task(task)
            && game_cpu != -1
            && avg::boost_type() != boost::CONSERVATIVE_BOOST
            && ffi::allowed(task, game_cpu)
            && ffi::active(game_cpu)
            && !ffi::halted(game_cpu)
            && possible(game_cpu)
                .is_some_and(|game| !ffi::oem_dedicated_curr(game, side) && !game.overutilized())
        {
            best_energy_cpu = game_cpu;
            env.fastpath = GAME_EXCLUSIVE_FASTPATH;
            break 'out;
        }

        let (order_index, end_index) =
            indices(task, task_boost, uclamp_boost, &mut energy_eval_needed);
        start_cpu = ffi::cluster_mask(order_index, 0).first();

        let is_rtg = lb::in_group(task);
        let curr_is_rtg = this.curr(side).is_some_and(lb::in_group);

        if ffi::task_util_trace_enabled() {
            start_t = ffi::now();
        }

        let rcu = rcu::read_lock();
        'unlock: {
            env.fastpath = NONE;
            env.need_idle = c_int::from(need_idle);

            if sync
                && (need_idle || (is_rtg && curr_is_rtg) || (OEM && !ffi::oem_prefers(task, cpu)))
            {
                sync = false;
            }

            if rt::sync_hint()
                && sync
                && bias_to_this_cpu(task, cpu, start_cpu)
                && !ffi::halted(cpu)
                && this.sibling_cluster() == -1
            {
                best_energy_cpu = cpu;
                env.fastpath = SYNC_WAKEUP;
                break 'unlock;
            }

            // A symmetric system has no performance domains: leave the choice to CFS.
            let Some(pd) = rd.and_then(|rd| rd.pd(&rcu)) else {
                return -1;
            };

            env.start_cpu = start_cpu;
            env.order_index = order_index;
            env.end_index = end_index;
            env.strict_max = is_rtg && task_boost == lb::BOOST_STRICT_MAX;
            env.skip_cpu = if many_wakeup(sibling_count_hint) {
                cpu
            } else {
                -1
            };

            target::find_best_target(
                &mut candidates,
                task,
                &mut env,
                &mut force_energy_eval,
                &rcu,
            );

            // Keep the original candidates when none are preferred.
            if OEM {
                ffi::oem_prefer_candidates(task, &mut candidates, &mut env.prefer_cpus);
            }

            // Bail out if no candidate was found.
            let weight = candidates.weight();
            if weight == 0 {
                break 'unlock;
            }

            let first_cpu = candidates.first();

            let wake = || policy::Wake {
                task,
                prev: prev_cpu,
                this: cpu,
                candidates: candidates.as_cpumask(),
                sync,
                util: task_util(task),
                min_util: env.min_util,
            };
            if let Some(chosen) = policy::select(policies, wake, &rcu) {
                best_energy_cpu = chosen.raw();
                env.fastpath = POLICY;
                break 'unlock;
            }

            if env.fastpath == CLUSTER_PACKING_FASTPATH && !force_energy_eval {
                best_energy_cpu = first_cpu;
                break 'unlock;
            }

            if weight == 1
                && (ffi::idle(first_cpu)
                    || first_cpu == prev_cpu
                    || (OEM && ffi::oem_replace_halted_prev(prev_cpu)))
            {
                best_energy_cpu = first_cpu;
                break 'unlock;
            }

            if need_idle && ffi::idle(first_cpu) {
                best_energy_cpu = first_cpu;
                break 'unlock;
            }

            if !energy_eval_needed && !force_energy_eval {
                let mut max_spare_cpu = first_cpu;
                for cpu in candidates.cpus() {
                    if capacity_spare_of(max_spare_cpu) < capacity_spare_of(cpu) {
                        max_spare_cpu = cpu;
                    }
                }
                best_energy_cpu = max_spare_cpu;
                break 'unlock;
            }

            if ffi::waking(task) {
                delta = task_util(task) as c_int;
            }

            // C starts both at ULONG_MAX.
            let prev_energy;
            let mut best_energy;
            if ffi::allowed(task, prev_cpu) && !prev.overutilized_by(delta) {
                prev_energy = estimate(task, prev_cpu, pd, &candidates, &env, &mut output, &rcu);
                best_energy = prev_energy;
                ffi::trace_compute_energy(task, prev_cpu, [prev_energy, 0, 0], 0, &output);
            } else {
                prev_energy = usize::MAX;
                best_energy = usize::MAX;
                if weight == 1 {
                    best_energy_cpu = first_cpu;
                    break 'unlock;
                }
            }

            // Select the best candidate energy-wise.
            for cpu in candidates.cpus() {
                if cpu == prev_cpu {
                    continue;
                }
                let Some(candidate) = possible(cpu) else {
                    continue;
                };

                let cur_energy = estimate(task, cpu, pd, &candidates, &env, &mut output, &rcu);

                if cur_energy < best_energy {
                    best_energy = cur_energy;
                    best_energy_cpu = cpu;
                } else if cur_energy == best_energy
                    && select_cpu_same_energy(candidate, best_energy_cpu, prev_cpu, &rcu)
                {
                    best_energy = cur_energy;
                    best_energy_cpu = cpu;
                }

                ffi::trace_compute_energy(
                    task,
                    cpu,
                    [cur_energy, prev_energy, best_energy],
                    best_energy_cpu as c_long as c_ulong,
                    &output,
                );
            }

            // Pick the previous CPU unless the best one saves more than 1/32 of its energy.
            if !(ffi::idle(best_energy_cpu)
                && possible(best_energy_cpu).is_some_and(|best| best.idle_exit_latency(&rcu) <= 1))
                && prev_energy != usize::MAX
                && best_energy_cpu != prev_cpu
                && prev_energy.wrapping_sub(best_energy) <= prev_energy >> 5
                && !higher_capacity(prev_cpu, start_cpu)
            {
                best_energy_cpu = prev_cpu;
            }
        }
        drop(rcu);
    }

    if best_energy_cpu < 0 || best_energy_cpu >= ffi::WALT_NR_CPUS {
        best_energy_cpu = prev_cpu;
    }

    let mut saved_preference = 0;
    if OEM {
        if !cfg!(CONFIG_LOCKDEP) && !ffi::task_util_trace_enabled() {
            return best_energy_cpu;
        }
        saved_preference = ffi::oem_begin_trace(&env.prefer_cpus);
    }
    ffi::trace_task_util(
        task,
        &TaskUtilTrace {
            candidates: candidates.first_word(),
            best_energy_cpu,
            sync,
            need_idle: env.need_idle,
            fastpath: env.fastpath,
            start_t,
            uclamp_boosted: uclamp_boost,
            start_cpu,
            yield_cnt: c_int::from(wts.yield_state() & ffi::YIELD_CNT_MASK),
        },
    );
    if OEM {
        ffi::oem_end_trace(saved_preference);
    }

    best_energy_cpu
}

/// C `walt_compute_energy(p, cpu, pd, candidates, fbt_env.prs, &output or NULL)`: the output is
/// zeroed and filled only while its trace event is enabled.
#[inline(always)]
fn estimate(
    task: &Task,
    cpu: c_int,
    pd: ffi::PerfDomain<'_>,
    candidates: &Mask,
    env: &Env,
    output: &mut ffi::EnergyOutput,
    rcu: &rcu::Guard,
) -> usize {
    let output = if ffi::compute_energy_trace_enabled() {
        *output = ffi::energy_output();
        Some(output)
    } else {
        None
    };
    energy::compute_energy(task, cpu, pd, candidates, &env.prs, output, rcu)
}

/// Stores the CPU that the placement chose into the hook's output, which holds `old`. The
/// output only takes a possible CPU; the scheduler treats every negative value alike (no
/// choice), so a refused -1 does not change what it does.
fn store(slot: &mut Slot, old: c_int, cpu: c_int) {
    if cpu == old {
        return;
    }
    if let Ok(cpu) = u32::try_from(cpu) {
        if let Some(cpu) = PossibleCpu::new(cpu) {
            slot.set(cpu);
        }
    }
}

/// C `walt_select_task_rq_fair()`: picks the CPU of the waking fair task `task` into
/// `target_cpu`, unless the OEM hook chose one or WALT is quiet.
pub(crate) fn select_task_rq_fair(
    task: &Task,
    prev_cpu: c_int,
    sd_flag: c_int,
    wake_flags: c_int,
    target_cpu: &mut Slot,
    side: ReadSide<'_>,
) {
    if boost::disabled() {
        return;
    }

    let old = target_cpu.raw();
    let mut chosen = old;
    if OEM {
        ffi::oem_select(task, prev_cpu, sd_flag, wake_flags, &mut chosen);
    }
    if chosen >= 0 || avg::quiet() {
        store(target_cpu, old, chosen);
        return;
    }
    let sync = ffi::sync(wake_flags);
    let sibling_count_hint = ffi::take_wake_q_count(task);

    let Some(prev) = possible(prev_cpu) else {
        return;
    };
    let cpu = find_energy_efficient_cpu(task, prev, sync, sibling_count_hint, true, side);
    store(target_cpu, old, cpu);
}

// SPDX-License-Identifier: GPL-2.0-only

//! The best target search of CFS placement (C `walt_find_best_target()`): per cluster, the
//! shallowest idle CPU or the busy CPU with the most spare capacity, plus the fallbacks and the
//! sibling clusters of the CPUs it found.

use core::pin::pin;
use lunar::{
    ffi::{
        c_int,
        c_uint, //
    },
    sync::rcu,
    task::Task, //
};

use super::{
    cpu_util_without,
    possible,
    target_ok,
    task_rtg_high_prio,
    uclamp_task_util,
    Env,
    ASSI_FASTPATH,
    CLUSTER_PACKING_FASTPATH,
    GAME_FASTPATH,
    OEM,
    PREV_CPU_FASTPATH, //
};
use crate::ffi::{
    cfs::{
        self as ffi,
        BestTargetTrace,
        Mask,
        OemContext,
        Preferred, //
    },
    lb::{
        self,
        Cpu, //
    }, //
};

/// C `DIRE_STRAITS_PREV_NR_LIMIT`.
const DIRE_STRAITS_PREV_NR_LIMIT: u32 = 10;

/// The state of one search, which persists across its retries (C's locals of
/// `walt_find_best_target()`).
struct Search<'a> {
    task: &'a Task,
    rcu: &'a rcu::Guard,
    preferred: Option<Preferred<'a>>,
    min_task_util: usize,
    prev_cpu: c_int,
    order_index: c_int,
    end_index: c_int,
    stop_index: c_int,
    rtg_high_prio_task: bool,
    most_spare_wake_cap: isize,
    most_spare_cap_cpu: c_int,
    least_nr_cpu: c_int,
    cpu_rq_runnable_cnt: c_uint,
    target_nr_rtg_high_prio: c_uint,
    target_max_spare_cap: isize,
    min_exit_latency: c_uint,
    best_idle_cuml_util: usize,
    exclude_cpus: bool,
    excluded_cpus: Mask,
    skip_keytask: bool,
    visited_clusters: [bool; ffi::MAX_CLUSTERS],
    search_sibling_cluster: c_uint,
}

impl Search<'_> {
    /// C's loop over the clusters, from `retry:` to the fallbacks.
    fn clusters(&mut self, candidates: &mut Mask, env: &mut Env) {
        loop {
            let mut cluster: c_int = 0;
            while cluster < lb::clusters() {
                if let Next::Stop = self.cluster(cluster, candidates, env) {
                    break;
                }
                cluster = cluster.wrapping_add(1);
            }

            // Idle or target CPUs are set when they are valid. Otherwise fall back to the CPU with
            // the most spare capacity, then to the previous CPU while it is active and has fewer
            // than DIRE_STRAITS_PREV_NR_LIMIT runnable tasks, then to the CPU with the fewest.
            if candidates.is_empty() {
                if self.most_spare_cap_cpu != -1 {
                    candidates.set(self.most_spare_cap_cpu);
                } else if ffi::active(self.prev_cpu)
                    && possible(self.prev_cpu)
                        .is_some_and(|prev| prev.rq().nr_running() < DIRE_STRAITS_PREV_NR_LIMIT)
                {
                    candidates.set(self.prev_cpu);
                } else if self.least_nr_cpu != -1 {
                    candidates.set(self.least_nr_cpu);
                } else if self.exclude_cpus {
                    // Retry with every CPU when the exclusion left none.
                    self.exclude_cpus = false;
                    continue;
                }
            }
            return;
        }
    }

    /// One cluster of the search: its best CPU joins the candidates.
    fn cluster(&mut self, cluster: c_int, candidates: &mut Mask, env: &mut Env) -> Next {
        let mut best_idle_cpu_cluster: c_int = -1;
        let mut target_cpu_cluster: c_int = -1;
        let mut best_complex_idle = 0;
        let mut prefer_cpu: c_int = -1;

        self.target_max_spare_cap = 0;
        self.min_exit_latency = c_int::MAX as c_uint;
        self.best_idle_cuml_util = usize::MAX;

        let task = self.task;
        let cluster_id;
        let mut visit_cpus;
        if self.search_sibling_cluster != 0 {
            if self.search_sibling_cluster as usize & 1usize.wrapping_shl(cluster as u32) == 0 {
                return Next::Cluster;
            }
            cluster_id = cluster;
            visit_cpus = Mask::of(task.cpus_ptr()).and(&ffi::sched_cluster_cpus(cluster));
        } else {
            let cpus = ffi::cluster_mask(self.order_index, cluster);
            visit_cpus = Mask::of(task.cpus_ptr()).and(&cpus);
            let Some(first) = possible(cpus.first()) else {
                return Next::Cluster;
            };
            cluster_id = first.cluster_id();
        }
        if self.exclude_cpus {
            visit_cpus = visit_cpus.andnot(&self.excluded_cpus);
        }

        if self.visited_clusters[cluster_id as usize] {
            return Next::Cluster;
        }
        self.visited_clusters[cluster_id as usize] = true;

        for i in visit_cpus.cpus() {
            let Some(cpu) = possible(i) else {
                continue;
            };
            let capacity_orig = cpu.capacity_orig();

            cpu.trace_cpu_util();
            // Record the busy time of the CPUs as the search visits them; past WALT_NR_CPUS
            // the index panics where C's bounds check traps.
            env.prs[i as usize] = cpu.prs();

            if reject(cpu, task, self.order_index, env.skip_cpu) {
                continue;
            }
            if OEM && ffi::oem_skip_candidate(task, i, &mut self.skip_keytask) {
                continue;
            }
            if prefer_cpu < 0 && self.preferred.is_some_and(|mask| mask.test(i)) {
                prefer_cpu = i;
            }

            // The task's blocked utilization is still accounted to its previous CPU, which so
            // gets a negative bias from the double accounting; it may be zero, though.
            let wake_cpu_util = cpu_util_without(cpu, task);
            let spare_wake_cap = capacity_orig.wrapping_sub(wake_cpu_util) as isize;

            if spare_wake_cap > self.most_spare_wake_cap {
                self.most_spare_wake_cap = spare_wake_cap;
                self.most_spare_cap_cpu = i;
            }

            // Keep track of the runnable tasks of each CPU: when none has spare capacity, the
            // one with the fewest runnable tasks.
            let nr_running = cpu.rq().nr_running();
            if nr_running < self.cpu_rq_runnable_cnt {
                self.cpu_rq_runnable_cnt = nr_running;
                self.least_nr_cpu = i;
            }

            // Ensure the minimum capacity that the task's boost requires.
            let new_cpu_util = wake_cpu_util.wrapping_add(self.min_task_util);
            if new_cpu_util > capacity_orig {
                continue;
            }

            // Prefer the idle CPU in the shallowest idle state, to spread tasks; the energy
            // estimate of the caller keeps the energy in check.
            if cpu.idle() {
                let idle_exit_latency = cpu.idle_exit_latency(self.rcu);
                let this_complex_idle = if complex_sibling_idle(cpu) { 1 } else { 0 };

                if this_complex_idle < best_complex_idle {
                    continue;
                }
                // Prefer the shallower idle state among CPUs of the same capacity.
                if idle_exit_latency > self.min_exit_latency {
                    continue;
                }

                let new_util_cuml = cpu.util_cum();
                if self.min_exit_latency == idle_exit_latency
                    && (best_idle_cpu_cluster == self.prev_cpu
                        || (i != self.prev_cpu && new_util_cuml > self.best_idle_cuml_util))
                {
                    continue;
                }

                self.min_exit_latency = idle_exit_latency;
                self.best_idle_cuml_util = new_util_cuml;
                best_idle_cpu_cluster = i;
                best_complex_idle = this_complex_idle;
                if self.preferred.is_some_and(|mask| mask.test(i)) {
                    prefer_cpu = i;
                }
                continue;
            }

            // Skip the busy CPUs once an idle one was found.
            if best_idle_cpu_cluster != -1 && (!OEM || best_idle_cpu_cluster == prefer_cpu) {
                continue;
            }

            // The capacity expected to be left once the task is enqueued here.
            let spare_cap = capacity_orig.wrapping_sub(new_cpu_util) as isize;

            // Spread the high priority tasks of related thread groups so that they do not
            // preempt each other.
            let nr_rtg_high_prio;
            if self.rtg_high_prio_task {
                nr_rtg_high_prio = cpu.nr_rtg_high_prio();
                if nr_rtg_high_prio > self.target_nr_rtg_high_prio {
                    continue;
                }
                // Favor the CPU with the most spare capacity.
                if nr_rtg_high_prio == self.target_nr_rtg_high_prio
                    && spare_cap < self.target_max_spare_cap
                {
                    continue;
                }
            } else {
                // Favor the CPU with the most spare capacity.
                if spare_cap < self.target_max_spare_cap {
                    continue;
                }
                nr_rtg_high_prio = cpu.nr_rtg_high_prio();
            }

            self.target_max_spare_cap = spare_cap;
            self.target_nr_rtg_high_prio = nr_rtg_high_prio;
            target_cpu_cluster = i;
            if self.preferred.is_some_and(|mask| mask.test(i)) {
                prefer_cpu = i;
            }
        }

        if prefer_cpu != -1 {
            candidates.set(prefer_cpu);
        } else if best_idle_cpu_cluster != -1 {
            candidates.set(best_idle_cpu_cluster);
        } else if target_cpu_cluster != -1 {
            candidates.set(target_cpu_cluster);
        }

        if cluster >= self.end_index
            && !candidates.is_empty()
            && target_ok(target_cpu_cluster, self.order_index)
        {
            return Next::Stop;
        }

        if self.most_spare_cap_cpu != -1 && (env.strict_max || cluster >= self.stop_index) {
            return Next::Stop;
        }
        Next::Cluster
    }

    /// C `out:`: the clusters of the candidates' siblings that the search has not visited yet.
    fn sibling_clusters(&mut self, candidates: &Mask) -> c_uint {
        self.search_sibling_cluster = 0;
        for cpu in candidates.cpus() {
            let Some(cpu) = possible(cpu) else {
                continue;
            };
            let sibling = cpu.sibling_cluster();
            if sibling >= 0 && !self.visited_clusters[sibling as usize] {
                self.search_sibling_cluster |= 1u32.wrapping_shl(sibling as u32);
            }
        }
        self.search_sibling_cluster
    }
}

/// What the search does after a cluster.
enum Next {
    Cluster,
    Stop,
}

/// C `is_complex_sibling_idle(cpu)`: the CPU's L2 sibling is idle.
#[inline(always)]
fn complex_sibling_idle(cpu: Cpu) -> bool {
    let sibling = ffi::l2_sibling(cpu);
    if sibling != -1 {
        return ffi::idle(sibling);
    }
    false
}

/// C `walt_should_reject_fbt_cpu()`.
#[inline(always)]
fn reject(cpu: Cpu, task: &Task, order_index: c_int, skip_cpu: c_int) -> bool {
    let id = cpu.raw();
    if !ffi::active(id) {
        return true;
    }
    if ffi::halted(id) {
        return true;
    }
    if order_index != 0 && ffi::partly_halted(id) {
        return true;
    }
    // The CPU is the target of an active migration that has not completed yet.
    if cpu.reserved() {
        return true;
    }
    if cpu.high_irq() {
        return true;
    }
    if skip_cpu == id {
        return true;
    }
    if cpu.mvp_tasks() > 0 && lb::boost(task) != lb::BOOST_STRICT_MAX {
        return true;
    }
    false
}

/// C `select_prev_cpu_fastpath(prev_cpu, start_cpu, order_index, p)`.
fn select_prev_cpu_fastpath(prev: Cpu, start_cpu: c_int, order_index: c_int, task: &Task) -> bool {
    let prev_cpu = prev.raw();
    if !ffi::active(prev_cpu) {
        return false;
    }
    if !prev.idle() {
        return false;
    }
    if !ffi::allowed(task, prev_cpu) {
        return false;
    }
    if ffi::halted(prev_cpu) {
        return false;
    }
    if prev.reserved() {
        return false;
    }
    if OEM && !ffi::oem_prefers(task, prev_cpu) {
        return false;
    }
    let valid_part_haltable_prev_cpu = ffi::part_haltable(prev_cpu)
        && ((order_index == 0 && ffi::partly_halted(prev_cpu))
            || (order_index == 1 && !ffi::partly_halted(prev_cpu)));
    let valid_prev_cpu =
        possible(start_cpu).is_some_and(|start| prev.cluster_id() == start.cluster_id());
    valid_part_haltable_prev_cpu || valid_prev_cpu
}

/// C `walt_find_best_target(NULL, candidates, p, fbt_env, force_energy_eval)`: adds the CPUs
/// that suit `task` to `candidates`, and records in `env` how it chose and the busy time of the
/// CPUs it visited. Sets `force_energy_eval` when it searched sibling clusters.
pub(super) fn find_best_target(
    candidates: &mut Mask,
    task: &Task,
    env: &mut Env,
    force_energy_eval: &mut bool,
    rcu: &rcu::Guard,
) {
    let min_task_util = uclamp_task_util(task);
    let prev_cpu = task.cpu() as c_int;
    let order_index = env.order_index;
    let end_index = env.end_index;
    let rtg_high_prio_task = task_rtg_high_prio(task);
    let context = pin!(OemContext::new());
    let context = context.into_ref();
    let mut chosen_cpu: c_int = -1;
    let start_cpu = env.start_cpu;

    env.min_util = min_task_util;
    let preferred = if OEM {
        context.init_search(task, start_cpu, order_index, end_index, min_task_util)
    } else {
        None
    };
    let mut search = Search {
        task,
        rcu,
        preferred,
        min_task_util,
        prev_cpu,
        order_index,
        end_index,
        stop_index: c_int::MAX,
        rtg_high_prio_task,
        most_spare_wake_cap: 0,
        most_spare_cap_cpu: -1,
        least_nr_cpu: -1,
        cpu_rq_runnable_cnt: c_uint::MAX,
        target_nr_rtg_high_prio: c_uint::MAX,
        target_max_spare_cap: 0,
        min_exit_latency: c_uint::MAX,
        best_idle_cuml_util: usize::MAX,
        exclude_cpus: false,
        excluded_cpus: Mask::new(),
        skip_keytask: false,
        visited_clusters: [false; ffi::MAX_CLUSTERS],
        search_sibling_cluster: 0,
    };

    // An I/O task worth a bigger cluster stops at the end of the bigger clusters.
    if order_index > 0 && lb::iowaited(task) && (!OEM || !ffi::oem_storage_boost_disabled()) {
        search.stop_index = lb::clusters().wrapping_sub(2);
        search.most_spare_wake_cap = isize::MIN;
    }

    if env.strict_max {
        search.most_spare_wake_cap = isize::MIN;
    }

    // The CPU that the OEM placement hook supplies is used as it is.
    if OEM {
        ffi::oem_trace_fastpath(task, start_cpu, &mut chosen_cpu);
    }

    'fastpath: {
        if chosen_cpu >= 0 {
            env.fastpath = ASSI_FASTPATH;
            candidates.set(chosen_cpu);
            break 'fastpath;
        }

        if OEM {
            search.exclude_cpus = ffi::oem_excluded_cpus(&mut search.excluded_cpus);
            chosen_cpu = context.fastpath(task);
            if chosen_cpu >= 0 {
                env.fastpath = GAME_FASTPATH;
                candidates.set(chosen_cpu);
                context.trace_select(task, chosen_cpu);
                break 'fastpath;
            }
        }

        // The fast path of the cluster's packing CPU.
        let packing_cpu = possible(start_cpu).map_or(-1, |start| ffi::packing_cpu(start, task));
        if packing_cpu >= 0 && !(search.exclude_cpus && search.excluded_cpus.test(packing_cpu)) {
            env.fastpath = CLUSTER_PACKING_FASTPATH;
            candidates.set(packing_cpu);
            if let Some(packing) = possible(packing_cpu) {
                search.visited_clusters[packing.cluster_id() as usize] = true;
            }
            break 'fastpath;
        }

        // The fast path of the previous CPU.
        let prev = possible(prev_cpu);
        if prev.is_some_and(|prev| select_prev_cpu_fastpath(prev, start_cpu, order_index, task))
            && !(search.exclude_cpus && search.excluded_cpus.test(prev_cpu))
        {
            env.fastpath = PREV_CPU_FASTPATH;
            candidates.set(prev_cpu);
            if let Some(prev) = prev {
                search.visited_clusters[prev.cluster_id() as usize] = true;
            }
            break 'fastpath;
        }

        search.clusters(candidates, env);
    }

    // Search the sibling clusters of the candidates too, then let the energy decide.
    while search.sibling_clusters(candidates) != 0 {
        *force_energy_eval = true;
        search.clusters(candidates, env);
    }

    ffi::trace_find_best_target(
        task,
        &BestTargetTrace {
            min_util: min_task_util,
            start_cpu,
            candidates: candidates.first_word(),
            most_spare_cap: search.most_spare_cap_cpu,
            order_index,
            end_index,
            skip: env.skip_cpu,
            most_spare_rq_cpu: search.least_nr_cpu,
            cpu_rq_runnable_cnt: search.cpu_rq_runnable_cnt,
        },
    );
}

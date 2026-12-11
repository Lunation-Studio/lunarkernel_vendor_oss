// SPDX-License-Identifier: GPL-2.0-only

//! Window statistics, task need, and delayed downscaling.
#![deny(unsafe_code)]

use super::{
    busy_pct,
    clusters,
    env,
    Cluster,
    CpuState,
    Mask,
    Relaxed, //
    Runtime,
    CLUSTER_STATE,
    LAST_NR_BIG, //
};
use env::{
    Metric,
    Stats, //
};

const MAX_NR_THRESHOLD: u32 = 4;
const ROTATION_HOLD_NS: u64 = 300_000_000;

#[inline(always)]
pub(super) fn active_count(mask: Mask) -> u32 {
    Mask(mask.0 & !env::halted().0 & !env::part_halted().0).count()
}

#[inline(always)]
fn sum(stats: Stats, mask: Mask, metric: Metric) -> i32 {
    stats.cpus(mask).fold(0i32, |sum, (_, sample)| {
        sum.wrapping_add(sample.read(metric))
    })
}

#[inline(always)]
fn sum_active(stats: Stats, mask: Mask, metric: Metric) -> i32 {
    stats
        .cpus(mask)
        .filter(|&(cpu, _)| !env::part_halted().has(cpu))
        .fold(0i32, |sum, (_, sample)| {
            sum.wrapping_add(sample.read(metric))
        })
}

#[inline(always)]
fn strict_need(stats: Stats, first: &Cluster) -> u32 {
    let mut total = sum_active(stats, first.mask(), Metric::Scaled) / 100;
    for cluster in clusters().skip(1) {
        let active = cluster.active_cpus.load(Relaxed) as i32;
        let scaled = sum_active(stats, cluster.mask(), Metric::Scaled) / 100;
        total = total.wrapping_add(scaled.wrapping_sub(active).max(0));
    }
    total as u32
}

#[inline(always)]
fn count_busy(cluster: &Cluster, runtime: &Runtime, cpus: &mut [CpuState]) -> u32 {
    cluster.active_cpus.store(cluster.active(), Relaxed);
    let threshold = cluster.active_cpus.load(Relaxed).saturating_sub(1) as usize;
    let (Some(up), Some(down)) = (cluster.up.get(threshold), cluster.down.get(threshold)) else {
        return 0;
    };
    let mut busy = 0u32;
    for cpu in runtime.lru.iter() {
        if let Some(state) = cpus.get_mut(cpu as usize) {
            if env::part_halted().has(cpu) {
                state.busy = false;
            } else {
                if busy_pct(cpu) >= up.load(Relaxed) || env::high_irqload(cpu) {
                    state.busy = true;
                } else if busy_pct(cpu) < down.load(Relaxed) {
                    state.busy = false;
                }
                busy = busy.wrapping_add(u32::from(state.busy));
            }
        }
    }
    busy
}

#[inline(always)]
pub(super) fn update(window: u64, wakeups: u32) {
    let stats = env::poll_stats();
    let mut big = 0i32;
    let mut giant = 0i32;
    {
        let mut state = env::lock();
        let state = &mut *state;
        for (cluster, runtime) in clusters().zip(&mut state.clusters) {
            if !cluster.inited.load(Relaxed) {
                continue;
            }
            let run_mask = Mask(cluster.nrrun_mask.load(Relaxed));
            let mut nr_need = sum_active(stats, run_mask, Metric::Running);
            if run_mask.0 & env::part_halted().0 != 0 && active_count(run_mask) <= nr_need as u32 {
                nr_need = nr_need.wrapping_sub(active_count(run_mask) as i32);
            }
            let nr_misfit = sum(
                stats,
                Mask(cluster.nrrun_misfit_mask.load(Relaxed)),
                Metric::Misfit,
            );
            let run_min = cluster.nrrun_min_misfit.load(Relaxed);
            let target_misfit = if nr_misfit as u32 > run_min {
                nr_misfit
            } else {
                0
            };
            runtime.nrrun = nr_need.wrapping_add(target_misfit);
            runtime.max_nr = stats
                .cpus(cluster.mask())
                .filter(|&(cpu, _)| !env::part_halted().has(cpu))
                .fold(0, |max, (_, sample)| max.max(sample.read(Metric::Max)))
                as u32;

            let assist_mask = Mask(cluster.assist_mask.load(Relaxed));
            let nr_assist = sum_active(stats, assist_mask, Metric::Running);
            let nr_misfit_assist = sum_active(
                stats,
                Mask(cluster.assist_misfit_mask.load(Relaxed)),
                Metric::Misfit,
            );
            let assist_min = cluster.assist_min_misfit.load(Relaxed);
            let target_assist = if nr_misfit_assist as u32 > assist_min {
                nr_misfit_assist
            } else {
                0
            };

            let first = core::ptr::eq(cluster, CLUSTER_STATE.first().unwrap_or(cluster));
            runtime.strict_nrrun = if first {
                strict_need(stats, cluster)
            } else {
                0
            };
            let assist_active = active_count(assist_mask);
            let assist_need = nr_assist.wrapping_add(target_assist) as u32;
            runtime.nr_assist = if assist_mask.0 & (env::claimed(false).0 | env::claimed(true).0)
                == 0
                && assist_need > assist_active
            {
                assist_need.wrapping_sub(assist_active)
            } else {
                0
            };
            runtime.nr_busy = count_busy(cluster, runtime, &mut state.cpus);
            env::trace_need(
                cluster.first_cpu.load(Relaxed) as i32,
                nr_need,
                nr_misfit,
                runtime.nrrun,
                run_min,
                runtime.max_nr as i32,
                runtime.strict_nrrun as i32,
                nr_assist,
                nr_misfit_assist,
                runtime.nr_assist as i32,
                runtime.nr_busy as i32,
                assist_min,
            );

            let metric = if first {
                Metric::Misfit
            } else {
                Metric::Running
            };
            let cluster_big = sum(stats, cluster.mask(), metric);
            cluster.nr_big.store(cluster_big as u32, Relaxed);
            big = big.wrapping_add(cluster_big);
            giant = giant.wrapping_add(sum(stats, cluster.mask(), Metric::Giant));
        }
    }
    LAST_NR_BIG.store(big as u32, Relaxed);
    env::update_smart_freq(window, giant, big, wakeups);
}

#[inline(always)]
fn task_need(cluster: &Cluster, state: &Runtime) -> u32 {
    if state.nrrun as u32 >= cluster.task_thres.load(Relaxed) {
        return cluster.num_cpus.load(Relaxed);
    }
    let mut need = state.nr_busy.wrapping_add(state.nr_assist) as i32;
    if state.nrrun > need {
        need = need.wrapping_add(1);
    }
    if state.max_nr > MAX_NR_THRESHOLD {
        need = need.wrapping_add(1);
    }
    (need as u32).max(state.strict_nrrun)
}

pub(super) fn evaluate(
    index: usize,
    cluster: &Cluster,
    wallclock: u64,
) -> Option<super::ClusterReady> {
    if !cluster.inited.load(super::Acquire) {
        return None;
    }
    let mut state = env::lock();
    let runtime = state.clusters.get_mut(index)?;
    let need = if cluster.boost.load(Relaxed) != 0 || !cluster.enable.load(Relaxed) || {
        let rotation = env::rotation_stop();
        rotation != 0 && wallclock.wrapping_sub(rotation) < ROTATION_HOLD_NS
    } {
        cluster.max_cpus.load(Relaxed)
    } else {
        task_need(cluster, runtime)
    };
    let new_need = cluster.limits(need);
    let last_need = cluster.need_cpus.load(Relaxed);
    let now = env::now_ms();
    let active = cluster.active_cpus.load(Relaxed);
    let adj_now = if new_need > active {
        true
    } else if new_need == last_need && new_need == active {
        runtime.need_ts = now;
        false
    } else {
        now.wrapping_sub(runtime.need_ts) >= i64::from(cluster.offline_delay_ms.load(Relaxed))
    };
    let possible =
        adj_now && cluster.adjustment_possible(new_need, cluster.active_cpus.load(Relaxed));
    if adj_now {
        runtime.need_ts = now;
        cluster.need_cpus.store(new_need, Relaxed);
    }
    env::trace_eval(
        cluster.first_cpu.load(Relaxed),
        last_need,
        new_need,
        cluster.active_cpus.load(Relaxed),
        adj_now,
        possible,
        runtime.need_ts,
    );
    possible.then_some(super::ClusterReady(()))
}

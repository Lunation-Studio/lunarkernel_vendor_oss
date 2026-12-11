// SPDX-License-Identifier: GPL-2.0-only

//! LRU selection and pause-reference accounting.
#![deny(unsafe_code)]

use super::{
    clusters,
    env,
    Cluster,
    Mask,
    Relaxed, //
};

#[derive(Clone, Copy)]
struct Selection {
    full: Mask,
    partial: Mask,
}

impl Selection {
    const EMPTY: Self = Self {
        full: Mask::EMPTY,
        partial: Mask::EMPTY,
    };

    fn apply(&mut self, pause: bool) {
        for (partial, mask) in [(true, &mut self.partial), (false, &mut self.full)] {
            let claimed = env::claimed(partial);
            mask.0 &= if pause { !claimed.0 } else { claimed.0 };
            let saved = *mask;
            if !env::has_cpu(saved) {
                continue;
            }
            if env::halt_core_ctl(mask, pause, partial) < 0 {
                env::log_halt_error(*mask, env::claimed(partial), pause, partial);
            } else {
                env::record_claims(saved, pause, partial);
            }
        }
    }
}

#[inline(never)]
pub(super) fn apply() {
    let mut pause = Selection::EMPTY;
    let mut resume = Selection::EMPTY;

    for (index, cluster) in clusters().enumerate() {
        cluster.active_cpus.store(cluster.active(), Relaxed);
        let need = cluster.limits(cluster.need_cpus.load(Relaxed));
        let active = cluster.active_cpus.load(Relaxed);
        if cluster.adjustment_possible(need, active) {
            env::log_adjust(cluster.first_cpu.load(Relaxed), active, need);
            if cluster.active_cpus.load(Relaxed) > need {
                select_pause(index, cluster, need, &mut pause);
            } else if cluster.active_cpus.load(Relaxed) < need {
                select_resume(index, cluster, need, &mut resume);
            }
        }
    }

    pause.apply(true);
    resume.apply(false);
}

fn select_pause(index: usize, cluster: &Cluster, need: u32, pause: &mut Selection) {
    let active = cluster.active_cpus.load(Relaxed);
    let mut pending = 0u32;
    let mut state = env::lock();
    let state = &mut *state;
    let Some(runtime) = state.clusters.get_mut(index) else {
        return;
    };
    let mut prefer = runtime.nr_not_preferred != 0;
    let order = runtime.lru;
    for cpu in order.iter() {
        let Some(data) = state.cpus.get(cpu as usize) else {
            continue;
        };
        if data.disabled || !env::is_active(cpu) {
            continue;
        }
        if active.wrapping_sub(pending) == need {
            break;
        }
        if data.busy || (prefer && !data.not_preferred) {
            continue;
        }
        env::log_select(cpu, true);
        pause.full.insert(cpu);
        pending = pending.wrapping_add(1);
        runtime.lru.move_to_tail(cpu);
    }

    if active.wrapping_sub(pending) > cluster.max_cpus.load(Relaxed) {
        loop {
            let order = runtime.lru;
            for cpu in order.iter() {
                let Some(data) = state.cpus.get(cpu as usize) else {
                    continue;
                };
                if data.disabled || !env::is_active(cpu) {
                    continue;
                }
                if active.wrapping_sub(pending) <= cluster.max_cpus.load(Relaxed) {
                    break;
                }
                // A CPU selected earlier is still active until the request is applied.
                // Counting it again would leave the cluster above max_cpus.
                if pause.full.has(cpu) {
                    continue;
                }
                if prefer && !data.not_preferred {
                    continue;
                }
                pause.full.insert(cpu);
                pending = pending.wrapping_add(1);
                runtime.lru.move_to_tail(cpu);
            }
            if !prefer || active.wrapping_sub(pending) <= cluster.max_cpus.load(Relaxed) {
                break;
            }
            prefer = false;
        }
    }

    let claims = env::claimed(true);
    let mut partial = cluster
        .min_partial_cpus
        .load(Relaxed)
        .wrapping_sub(claims.count()) as i32;
    let order = runtime.lru;
    for cpu in order.iter() {
        if partial <= 0 {
            break;
        }
        if pause.full.has(cpu) && !env::claimed(true).has(cpu) {
            pause.partial.insert(cpu);
            pause.full.remove(cpu);
            partial = partial.wrapping_sub(1);
            runtime.lru.move_to_tail(cpu);
        }
    }
}

fn select_resume(index: usize, cluster: &Cluster, need: u32, resume: &mut Selection) {
    let pending = resume_pass(index, cluster, need, resume, false, 0);
    if cluster.active_cpus.load(Relaxed).wrapping_add(pending) != need {
        resume_pass(index, cluster, need, resume, true, pending);
    }
    // Both passes select by either claim. A CPU that only a partial pause holds is
    // released by the partial resume, so derive that mask whichever pass finished.
    resume.partial = Mask(resume.full.0 & env::claimed(true).0);
}

/// Selects claimed, inactive CPUs to resume, starting from `pending` CPUs that an
/// earlier pass already selected, and returns the new total.
fn resume_pass(
    index: usize,
    cluster: &Cluster,
    need: u32,
    resume: &mut Selection,
    force: bool,
    pending: u32,
) -> u32 {
    let active = cluster.active_cpus.load(Relaxed);
    let mut pending = pending;
    let mut state = env::lock();
    let state = &mut *state;
    let Some(runtime) = state.clusters.get_mut(index) else {
        return 0;
    };
    let order = runtime.lru;
    for cpu in order.iter() {
        if !env::claimed(false).has(cpu) && !env::claimed(true).has(cpu) {
            continue;
        }
        // The forced pass sees the CPUs of the first pass again: they stay inactive
        // until the request is applied.
        if resume.full.has(cpu) {
            continue;
        }
        if env::is_active(cpu)
            || (!force
                && state
                    .cpus
                    .get(cpu as usize)
                    .is_some_and(|data| data.not_preferred))
        {
            continue;
        }
        if active.wrapping_add(pending) == need {
            break;
        }
        env::log_select(cpu, false);
        resume.full.insert(cpu);
        pending = pending.wrapping_add(1);
        runtime.lru.move_to_tail(cpu);
    }
    pending
}

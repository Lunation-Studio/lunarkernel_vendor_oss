// SPDX-License-Identifier: GPL-2.0-only

//! Frequency selection under the WALT policy update lock.
#![deny(unsafe_code)]

use super::*;
use lunar::cpu::PossibleCpu;

pub(super) const TARGET_LOAD: usize = 80;
const NL_RATIO: usize = 75;

#[inline(never)]
pub(crate) fn map_util_freq(util: usize, state: State<'_>, cap: usize) -> usize {
    let util = util.min(MAX_UTIL);
    let max = state.policy().hardware_max() as usize;
    let mut multiplier = max.wrapping_add(max >> 2);
    for index in 0..ZONES {
        let threshold = state.zone_threshold(index);
        if threshold == -1 {
            break;
        }
        if util <= threshold as usize {
            multiplier = state.zone_factor(index) as usize;
            break;
        }
    }
    multiplier.wrapping_mul(util).checked_div(cap).unwrap_or(0)
}

#[inline(always)]
pub(super) fn record_next(state: State<'_>, time: u64, next: u32, raw: u32) {
    state.set_cached(raw);
    state.set_next(next);
    state.set_last_update(time);
}

#[inline(always)]
fn update_next(state: State<'_>, time: u64, next: u32, raw: u32) -> bool {
    let previous = state.next();
    if previous == next {
        return false;
    }
    let elapsed = time.wrapping_sub(state.last_update()) as i64;
    if (next > previous && elapsed < state.up_rate())
        || (next < previous && elapsed < state.down_rate())
    {
        state.set_cached(0);
        return false;
    }
    record_next(state, time, next, raw);
    true
}

#[inline(always)]
fn cap_smart(state: State<'_>, cluster: Cluster, driver: Cpu, frequency: u32) -> u32 {
    if cluster.lrpb() {
        return frequency;
    }
    let legacy = cluster.smart_cap();
    let mut cap = legacy;
    let mut reason = CPUFREQ_REASON_SMART_FREQ_BIT;
    if cluster.ipc_active() {
        let ipc = state.ipc_freq();
        if legacy < ipc {
            cap = ipc;
            reason = CPUFREQ_REASON_IPC_SMART_FREQ_BIT;
        } else if legacy == ipc {
            reason |= CPUFREQ_REASON_IPC_SMART_FREQ_BIT;
        }
    }
    if frequency > cap {
        driver.add_reason(reason);
        return cap;
    }
    frequency
}

#[inline(always)]
fn cleanup(state: State<'_>) {
    for index in mask_cpus(state.policy().cpus()) {
        let cpu = cpu_slot(index);
        cpu.set_rtg(false);
        cpu.set_hispeed(false);
        cpu.set_conservative(false);
        cpu.set_reasons(0);
    }
    state.set_rtg(false);
    state.set_hispeed(false);
    state.set_conservative(false);
}

#[inline(always)]
fn next_freq(state: State<'_>, util: usize, max: usize, cpu: Cpu, time: u64) -> u32 {
    let policy = state.policy();
    let tunables = state.tunables();
    let driving_cpu = PossibleCpu::new(state.driving()).unwrap_or_else(|| cpu.cpu());
    let mut driver = cpu_slot(driving_cpu);
    let thermal = thermal_isolated(policy);
    if thermal_enabled() {
        if thermal {
            let freq = if state.thermal() {
                0
            } else {
                state.set_thermal(true);
                let freq = policy.select_first_frequency().unwrap_or(0);
                record_next(state, time, freq, freq);
                freq
            };
            trace_next(state, util, max, freq, freq, driver, freq);
            state.count_reasons_if_enabled();
            return freq;
        }
        if state.thermal() {
            state.set_thermal(false);
            state.set_needs_update(true);
        }
    }

    let raw_freq = map_util_freq(util, state, max) as u32;
    let mut adjusted = raw_freq;
    if state.rtg() {
        for index in mask_cpus(policy.cpus()) {
            let candidate = cpu_slot(index);
            let freq = tunables.rtg_freq();
            if freq > adjusted && candidate.rtg() {
                adjusted = freq;
                driver = candidate;
                driver.add_reason(CPUFREQ_REASON_RTG_BOOST_BIT);
                break;
            }
        }
    }
    if state.hispeed() {
        for index in mask_cpus(policy.cpus()) {
            let candidate = cpu_slot(index);
            let freq = tunables.hispeed_freq();
            if freq > adjusted && candidate.hispeed() {
                adjusted = freq;
                driver = candidate;
                driver.add_reason(CPUFREQ_REASON_HISPEED_BIT);
                break;
            }
        }
    }
    if state.conservative() {
        for index in mask_cpus(policy.cpus()) {
            let candidate = cpu_slot(index);
            let freq = (policy.hardware_max() as usize)
                .wrapping_mul(candidate.pl())
                .checked_div(capacity(candidate.cpu()))
                .unwrap_or(0) as u32;
            if freq > adjusted && candidate.conservative() {
                adjusted = freq;
                driver = candidate;
                driver.add_reason(CPUFREQ_REASON_PL_BIT);
                break;
            }
        }
    }

    let Some(cluster) = PossibleCpu::new(policy.cpu()).and_then(ffi::cluster) else {
        return 0;
    };
    let skip = cluster.partial() && state_one() && !adaptive_on_partial_halt();
    let mut freq = adjusted;
    if cpu.trailblazer() && freq < cluster.trailblazer_floor() && trailblazer_enabled() {
        freq = cluster.trailblazer_floor();
        driver.add_reason(CPUFREQ_REASON_TRAILBLAZER_STATE_BIT);
    }

    let mut low = 0;
    let mut high = 0;
    if tunables.adaptive_high() != 0 && !skip {
        if adjusted < adaptive_level(state) {
            freq = adaptive_level(state);
            driver.add_reason(CPUFREQ_REASON_ADAPTIVE_LVL_1_BIT);
        } else if adjusted < adaptive_low(state) {
            freq = adaptive_low(state);
            driver.add_reason(CPUFREQ_REASON_ADAPTIVE_LOW_BIT);
        } else if adjusted <= adaptive_high(state) {
            freq = adaptive_high(state);
            driver.add_reason(CPUFREQ_REASON_ADAPTIVE_HIGH_BIT);
        }
        low = adaptive_low(state);
        high = adaptive_high(state);
    }

    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
    fuse_floor(&mut freq, cluster, cpu, driver);
    freq = cap_smart(state, cluster, driver, freq);
    if freq > cluster.high_cap() {
        freq = cluster.high_cap();
        driver.add_reason(CPUFREQ_REASON_HIGH_PERF_CAP_BIT);
    }
    if freq > cluster.partial_cap() {
        freq = cluster.partial_cap();
        driver.add_reason(CPUFREQ_REASON_PARTIAL_HALT_CAP_BIT);
    }
    freq = platform_freq(state, util, max, freq, low, high, driver.reasons());
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
    if camera_enabled() != 0 {
        freq = camera_freq(state, util, freq);
    }
    if driver.flags() & WALT_CPUFREQ_UCLAMP_BIT != 0 && clamped_freq(driving_cpu) {
        driver.add_reason(CPUFREQ_REASON_UCLAMP_BIT);
    }

    let resolve = state.cached() == 0 || freq != state.cached() || state.needs_update();
    let final_freq = if resolve {
        let resolved = policy.resolve(freq);
        if update_next(state, time, resolved, freq) {
            resolved
        } else {
            0
        }
    } else {
        0
    };
    trace_next(state, util, max, raw_freq, freq, driver, final_freq);
    state.count_reasons_if_enabled();
    if resolve {
        state.set_needs_update(false);
    }
    final_freq
}

#[inline(always)]
fn adjust_util(
    state: State<'_>,
    cpu: Cpu,
    cpu_util: usize,
    nl: usize,
    util: &mut usize,
    max: usize,
) {
    let rollover = cpu.flags() & WALT_CPUFREQ_ROLLOVER_BIT != 0;
    let rtg = cpu.rtg_active();
    let ed = cpu.ed_active() && ed_boost() != 0;
    let pl = cpu.pl();
    let nbl = cpu.non_boosted().checked_div(scale_divisor()).unwrap_or(0) as usize;
    let (boost, min_util) = state.tunables().with_targets(|values| {
        let mut boost = values.first().copied().unwrap_or(0);
        let mut minimum = 0;
        for pair in values.get(1..).unwrap_or_default().chunks_exact(2) {
            if let [threshold, next] = pair {
                if *util < *threshold as usize {
                    break;
                }
                boost = *next;
                minimum = *threshold as usize;
            }
        }
        (boost, minimum)
    });
    *util = mult_frac(*util, 100i32.wrapping_add(boost) as usize, 100).max(min_util);

    let index = cpu.cpu();
    let rq = runqueue(index);
    if rq.uclamp_max() < SCALE {
        if ed {
            cpu.add_reason(CPUFREQ_REASON_EARLY_DET_BIT);
        }
        return;
    }
    if rq.uclamp_max() >= SCALE && rtg && (!partly_halted(index) || !state_one()) {
        state.set_rtg(true);
        cpu.set_rtg(true);
    }
    let mut hiload = rq.uclamp_max() >= SCALE
        && rollover
        && nbl
            >= mult_frac(
                state.avg_cap(),
                state.tunables().hispeed_load() as usize,
                100,
            );
    if partly_halted(index) && state_one() {
        hiload = false;
    }
    if state.avg_cap() < state.hispeed_cond() {
        hiload = false;
    }
    if hiload {
        state.set_hispeed(true);
        cpu.set_hispeed(true);
        if nl >= mult_frac(cpu_util, NL_RATIO, 100) {
            max_and_reason(state, cpu, util, max, CPUFREQ_REASON_NWD_BIT);
        }
    }
    if rq.uclamp_max() >= SCALE && state.tunables().pl() {
        if conservative_pl() != 0 {
            state.set_conservative(true);
            cpu.set_conservative(true);
        } else {
            max_and_reason(state, cpu, util, pl, CPUFREQ_REASON_PL_BIT);
        }
    }
    if ed {
        cpu.add_reason(CPUFREQ_REASON_EARLY_DET_BIT);
    }
    *util = (*util).max(min_util);
}

#[inline(always)]
fn max_and_reason(state: State<'_>, cpu: Cpu, util: &mut usize, boosted: usize, reason: u32) {
    if boosted != 0 && boosted >= *util {
        *util = boosted;
        cpu.set_reasons(reason);
        state.set_driving(cpu.id());
    }
}

#[inline(never)]
pub(super) fn next_shared(state: State<'_>, cpu: Cpu, time: u64) -> u32 {
    let mut util = 0;
    let boost = state.tunables().boost();
    let max = capacity(cpu.cpu());
    for index in mask_cpus(state.policy().cpus()) {
        let candidate = cpu_slot(index);
        let mut current = candidate.util();
        let mut nl = candidate.nl();
        if boost != 0 {
            let factor = boost.wrapping_add(100) as usize;
            current = mult_frac(current, factor, 100);
            nl = mult_frac(nl, factor, 100);
        }
        #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
        kt_boost(index, candidate, &mut current);
        if uclamp_used() {
            let rq = runqueue(candidate.cpu());
            let min = rq.uclamp_min();
            let max = rq.uclamp_max();
            current = if min >= max {
                min
            } else {
                current.max(min).min(max)
            };
        }
        if current > util {
            util = current;
            state.set_driving(index.id());
        }
        adjust_util(state, candidate, current, nl, &mut util, max);
        #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
        oem_sample(
            index,
            current,
            max,
            (state.zone_threshold(0), state.zone_factor(0)),
        );
    }
    let frequency = next_freq(state, util, max, cpu, time);
    cleanup(state);
    frequency
}

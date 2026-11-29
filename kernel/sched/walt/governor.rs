// SPDX-License-Identifier: GPL-2.0-only

//! WALT CPUFreq governor lifecycle and scheduler updates.
#![deny(unsafe_code)]

use crate::ffi::governor::{
    self as ffi,
    *, //
};
use lunar::{
    cpufreq::governor::Policy,
    prelude::*, //
};

mod frequency;
pub(super) mod tunables;

pub(crate) use frequency::map_util_freq;

pub(super) fn init(policy: Policy<'_>) -> Result {
    policy.enable_fast_switch();
    if policy.fast_switch_possible() && !policy.fast_switch_enabled() {
        fast_switch_failure();
    }
    let result = (|| {
        let state = Owned::new(policy)?;
        state.init_worker()?;
        state.publish()
    })();
    if result.is_err() {
        policy.disable_fast_switch();
    }
    result
}

pub(super) fn start(attached: &Attached<'_>) {
    let state = attached.state();
    let policy = state.policy();
    let tunables = state.tunables();
    policy.clear_efficiencies();
    state.set_up_rate(i64::from(tunables.up_us()) * 1_000);
    state.set_down_rate(i64::from(tunables.down_us()) * 1_000);
    tunables::update_min_rate(state);
    state.set_last_update(0);
    state.set_next(0);
    state.set_limits_changed(false);
    state.set_needs_update(false);
    state.set_cached(0);
    for cpu in mask_cpus(policy.cpus()) {
        attached.reset_cpu(cpu);
    }
    for cpu in mask_cpus(policy.cpus()) {
        attached.install(cpu);
    }
    set_disabled(false);
}

pub(super) fn stop(attached: &Attached<'_>) {
    for cpu in mask_cpus(attached.state().policy().cpus()) {
        attached.remove(cpu);
    }
    attached.drain();
    set_disabled(true);
}

pub(super) fn limits(state: State<'_>) {
    let policy = state.policy();
    count_limits(policy);
    if policy.fast_switch_enabled() {
        let _guard = state.lock_irq();
        if !state.thermal() {
            let current = policy.current();
            let time = now();
            let resolved = policy.resolve(current);
            if state.next() != resolved {
                frequency::record_next(state, time, resolved, resolved);
                fast_switch(state, time, resolved);
            }
        }
    } else {
        state.with_work_mutex(|| {
            {
                let _guard = state.lock_irq();
                track_cycles(state, policy.current(), now());
            }
            policy.apply_limits();
        });
    }
    state.set_limits_changed(true);
}

#[inline(always)]
pub(super) fn update(update: &Update<'_>, time: u64, flags: u32) {
    let state = update.state();
    let cpu = update.cpu();
    if flags & WALT_CPUFREQ_SMART_FREQ_BIT != 0 {
        update.with_lock(|| {
            if let Some(cluster) = ffi::cluster(cpu.cpu()) {
                state.set_ipc_freq(ipc_freq(cpu.cpu(), time));
                cluster.update_capacities();
            }
            commit(state, cpu, time);
        });
        return;
    }
    if !state.tunables().pl() && flags & WALT_CPUFREQ_PL_BIT != 0 {
        return;
    }
    cpu.refresh(flags);
    update.with_lock(|| {
        calc_avg_cap(state, cpu.ws(), state.policy().current());
        trace_util(state, cpu, flags);
        if should_update(state, time) && flags & WALT_CPUFREQ_CONTINUE_BIT == 0 {
            commit(state, cpu, time);
        }
    });
}

#[inline(always)]
fn commit(state: State<'_>, cpu: Cpu, time: u64) {
    let next = frequency::next_shared(state, cpu, time);
    if next != 0 {
        if state.policy().fast_switch_enabled() {
            fast_switch(state, time, next);
        } else {
            state.queue();
        }
    }
}

#[inline(always)]
fn should_update(state: State<'_>, time: u64) -> bool {
    if state.limits_changed() {
        state.set_limits_changed(false);
        state.set_needs_update(true);
        return true;
    }
    time.wrapping_sub(state.last_update()) as i64 >= state.min_rate()
}

#[inline(always)]
fn fast_switch(state: State<'_>, time: u64, next: u32) {
    let policy = state.policy();
    track_cycles(state, policy.current(), time);
    policy.fast_switch(next);
}

pub(super) fn slow_work(state: State<'_>) {
    let policy = state.policy();
    let frequency = {
        let _guard = state.lock_irq();
        let frequency = state.next();
        track_cycles(state, policy.current(), now());
        frequency
    };
    state.with_work_mutex(|| policy.target_at_least(frequency));
}

#[inline(always)]
fn track_cycles(state: State<'_>, previous: u32, time: u64) {
    let time = time.min(state.last_ws().wrapping_add(window()));
    let elapsed = time.wrapping_sub(state.last_cycle());
    let cycles = elapsed.wrapping_mul(u64::from(previous)) / 1_000_000;
    state.set_cycles(state.cycles().wrapping_add(cycles));
    state.set_last_cycle(time);
}

#[inline(always)]
fn calc_avg_cap(state: State<'_>, current: u64, previous: u32) {
    let last = state.last_ws();
    if current < last {
        dump_backwards(state, current, last);
    }
    if current <= last {
        return;
    }
    let avg_freq = if current > last.wrapping_add(window()) {
        state.set_last_cycle(current);
        previous
    } else {
        track_cycles(state, previous, current);
        (state.cycles() as u32)
            .checked_div((window() / 1_000_000) as u32)
            .unwrap_or(0)
    };
    state.set_avg_cap(freq_to_util(state.policy(), avg_freq));
    state.set_cycles(0);
    state.set_last_ws(current);
}

#[inline(always)]
fn mult_frac(value: usize, numerator: usize, denominator: usize) -> usize {
    if denominator == 0 {
        return 0;
    }
    let quotient = value / denominator;
    let remainder = value % denominator;
    quotient
        .wrapping_mul(numerator)
        .wrapping_add(remainder.wrapping_mul(numerator) / denominator)
}

#[inline(always)]
fn freq_to_util(policy: Policy<'_>, frequency: u32) -> usize {
    let cap = lunar::cpu::PossibleCpu::new(policy.cpu()).map_or(0, capacity);
    mult_frac(cap, frequency as usize, policy.hardware_max() as usize)
}

#[inline(always)]
pub(super) fn adaptive_level(state: State<'_>) -> u32 {
    let tunables = state.tunables();
    tunables.adaptive_level().max(tunables.kernel_level())
}

#[inline(always)]
pub(super) fn adaptive_low(state: State<'_>) -> u32 {
    let tunables = state.tunables();
    tunables.adaptive_low().max(tunables.kernel_low())
}

#[inline(always)]
pub(super) fn adaptive_high(state: State<'_>) -> u32 {
    let tunables = state.tunables();
    tunables.adaptive_high().max(tunables.kernel_high())
}

pub(super) fn set_adaptive(state: State<'_>, mut level: u32, low: u32, high: u32) -> Result {
    if low != 0 && level == 0 {
        level = low;
    }
    let policy = state.policy();
    if policy.min() > level || policy.max() < high || low < level || low > high {
        return Err(EINVAL);
    }
    let tunables = state.tunables();
    tunables.set_kernel_level(level);
    tunables.set_kernel_low(low);
    tunables.set_kernel_high(high);
    Ok(())
}

pub(super) fn reset_adaptive(state: State<'_>) {
    let tunables = state.tunables();
    tunables.set_kernel_level(0);
    tunables.set_kernel_low(0);
    tunables.set_kernel_high(0);
}

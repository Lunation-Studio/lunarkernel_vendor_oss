// SPDX-License-Identifier: GPL-2.0-only

//! Governor sysfs values, C-compatible parsing and per-policy cache rules.
#![deny(unsafe_code)]

use super::{
    frequency::TARGET_LOAD,
    *, //
};
use core::ffi::CStr;
use lunar::{
    parse,
    sync::StaticMutex,
    sysfs::SysfsBuf, //
};

static MIN_RATE_LOCK: StaticMutex<()> = StaticMutex::new(());
static TARGET_LOAD_LOCK: StaticMutex<()> = StaticMutex::new(());

pub(crate) fn init_locks() -> Result {
    MIN_RATE_LOCK.init_c(c"min_rate_lock")?;
    TARGET_LOAD_LOCK.init_c(c"target_load_lock")
}

pub(super) fn update_min_rate(state: State<'_>) {
    if let Ok(_guard) = MIN_RATE_LOCK.lock() {
        state.set_min_rate(state.up_rate().min(state.down_rate()));
    }
}

fn reset_zones(state: State<'_>) {
    let tunables = state.tunables();
    for index in 0..ZONES {
        tunables.set_zone_pct(index, -1, -1);
        state.set_zone(index, -1, -1);
    }
}

pub(crate) fn defaults(state: State<'_>) {
    let tunables = state.tunables();
    tunables.set_hispeed_load(90);
    reset_zones(state);
    tunables.set_rtg_freq(default_rtg(state.policy().cpu()));
}

pub(crate) fn inflate(state: State<'_>) {
    let policy = state.policy();
    let fmax = policy.hardware_max() as usize;
    let cap = lunar::cpu::PossibleCpu::new(policy.cpu()).map_or(0, capacity);
    for index in 0..ZONES {
        let (threshold, percent) = state.tunables().zone_pct(index);
        if threshold == -1 {
            break;
        }
        let threshold = (threshold as usize)
            .wrapping_mul(cap)
            .checked_div(fmax)
            .unwrap_or(0);
        let factor = fmax
            .wrapping_mul(100)
            .checked_div(percent as usize)
            .unwrap_or(0);
        state.set_zone(index, threshold as i32, factor as i32);
    }
}

pub(crate) fn copy(source: Tunables<'_>, dest: Tunables<'_>) {
    dest.set_pl(source.pl());
    dest.set_hispeed_load(source.hispeed_load());
    dest.set_rtg_freq(source.rtg_freq());
    dest.set_hispeed_freq(source.hispeed_freq());
    dest.set_hispeed_cond_freq(source.hispeed_cond_freq());
    dest.set_up_us(source.up_us());
    dest.set_down_us(source.down_us());
    dest.set_boost(source.boost());
    dest.set_adaptive_level(source.adaptive_level());
    dest.set_adaptive_low(source.adaptive_low());
    dest.set_adaptive_high(source.adaptive_high());
    dest.set_kernel_level(source.kernel_level());
    dest.set_kernel_low(source.kernel_low());
    dest.set_kernel_high(source.kernel_high());
    for index in 0..ZONES {
        let (threshold, percent) = source.zone_pct(index);
        dest.set_zone_pct(index, threshold, percent);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Attr {
    Up,
    Down,
    HispeedLoad,
    HispeedFreq,
    HispeedCond,
    Rtg,
    Pl,
    Targets,
    Boost,
    AdaptiveLevel,
    AdaptiveLow,
    AdaptiveHigh,
    Zones,
}

pub(crate) fn show(attr: Attr, state: State<'_>, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let tunables = state.tunables();
    let value = match attr {
        Attr::Up => tunables.up_us(),
        Attr::Down => tunables.down_us(),
        Attr::HispeedLoad => tunables.hispeed_load(),
        Attr::HispeedFreq => tunables.hispeed_freq(),
        Attr::HispeedCond => tunables.hispeed_cond_freq(),
        Attr::Rtg => tunables.rtg_freq(),
        Attr::Pl => u32::from(tunables.pl()),
        Attr::Targets => return show_targets(state, output),
        Attr::Boost => return output.write_fmt(format_args!("{}\n", tunables.boost())),
        Attr::AdaptiveLevel => tunables.adaptive_level(),
        Attr::AdaptiveLow => tunables.adaptive_low(),
        Attr::AdaptiveHigh => tunables.adaptive_high(),
        Attr::Zones => return show_zones(state, output),
    };
    output.write_fmt(format_args!("{value}\n"))
}

fn show_targets(state: State<'_>, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let policy = state.policy();
    let fmax = policy.hardware_max() as usize;
    let cap = lunar::cpu::PossibleCpu::new(policy.cpu()).map_or(0, capacity);
    state.tunables().with_targets(|targets| {
        for (index, &target) in targets.iter().enumerate() {
            if index & 1 != 0 {
                let freq = fmax
                    .wrapping_mul(target as usize)
                    .checked_div(cap)
                    .unwrap_or(0) as i32;
                output.write_fmt(format_args!("{freq}:"))?;
            } else {
                output.write_fmt(format_args!("{target} "))?;
            }
        }
        output.replace_last(b'\n');
        Ok(output.len())
    })
}

fn show_zones(state: State<'_>, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let initialized = lunar::cpu::PossibleCpu::new(state.policy().cpu())
        .and_then(ffi::cluster)
        .is_some_and(|cluster| zone_initialized(cluster.id()));
    if !initialized {
        return output.write_fmt(format_args!("{} {TARGET_LOAD}\n", i32::MAX));
    }
    for index in 0..ZONES {
        let (threshold, percent) = state.tunables().zone_pct(index);
        if threshold == -1 {
            break;
        }
        output.write_fmt(format_args!("{threshold} {percent} "))?;
    }
    output.write_fmt(format_args!("\n"))
}

pub(crate) fn store(attr: Attr, state: State<'_>, input: &CStr) -> Result {
    let tunables = state.tunables();
    match attr {
        Attr::Pl => tunables.set_pl(parse::boolean(input).map_err(|_| EINVAL)?),
        Attr::Targets => return store_targets(state, input),
        Attr::Boost => {
            let value = parse::decimal_int(input).map_err(|_| EINVAL)?;
            if !(-100..=1000).contains(&value) {
                return Err(EINVAL);
            }
            tunables.set_boost(value);
            rerun(state.policy().cpu());
        }
        Attr::Zones => return store_zones(state, input),
        _ => {
            let value = parse::decimal_uint(input).map_err(|_| EINVAL)?;
            match attr {
                Attr::Up => {
                    tunables.set_up_us(value);
                    state.set_up_rate(i64::from(value) * 1_000);
                    update_min_rate(state);
                }
                Attr::Down => {
                    tunables.set_down_us(value);
                    state.set_down_rate(i64::from(value) * 1_000);
                    update_min_rate(state);
                }
                Attr::HispeedLoad => tunables.set_hispeed_load(value.min(100)),
                Attr::HispeedFreq => tunables.set_hispeed_freq(value),
                Attr::HispeedCond => {
                    tunables.set_hispeed_cond_freq(value);
                    let _guard = state.lock_irq();
                    state.set_hispeed_cond(freq_to_util(state.policy(), value));
                }
                Attr::Rtg => tunables.set_rtg_freq(value),
                Attr::AdaptiveLevel => tunables.set_adaptive_level(value),
                Attr::AdaptiveLow => tunables.set_adaptive_low(value),
                Attr::AdaptiveHigh => tunables.set_adaptive_high(value),
                _ => return Err(EINVAL),
            }
        }
    }
    Ok(())
}

fn tokens(
    mut remaining: &mut [u8],
    separator: impl Fn(u8) -> bool,
    mut consume: impl FnMut(&CStr) -> Result,
) -> Result {
    loop {
        let end = remaining
            .iter()
            .position(|byte| *byte == 0 || separator(*byte))
            .ok_or(EINVAL)?;
        let (token, rest) = remaining.split_at_mut(end + 1);
        let end = token.last_mut().ok_or(EINVAL)?;
        let last = *end == 0;
        *end = 0;
        consume(CStr::from_bytes_with_nul(token).map_err(|_| EINVAL)?)?;
        if last {
            return Ok(());
        }
        remaining = rest;
    }
}

fn store_targets(state: State<'_>, input: &CStr) -> Result {
    let delimiter = |byte| byte == b' ' || byte == b':';
    let ntokens = 1 + input
        .to_bytes()
        .iter()
        .skip(1)
        .filter(|byte| delimiter(**byte))
        .count();
    if ntokens & 1 == 0 {
        return Err(EINVAL);
    }
    let mut targets = KVec::with_capacity(ntokens, GFP_KERNEL)?;
    let mut copy = KVec::with_capacity(input.to_bytes_with_nul().len(), GFP_KERNEL)?;
    for &byte in input.to_bytes_with_nul() {
        copy.push(byte, GFP_KERNEL)?;
    }
    tokens(&mut copy, delimiter, |token| {
        if targets.len() == ntokens {
            return Err(EINVAL);
        }
        let value = parse::decimal_int(token).map_err(|_| EINVAL)?;
        targets.push(value, GFP_KERNEL)?;
        Ok(())
    })?;
    if targets.len() != ntokens {
        return Err(EINVAL);
    }
    drop(copy);
    state.tunables().replace_targets(targets, |values| {
        for threshold in values.iter_mut().skip(1).step_by(2) {
            *threshold = mult_frac(
                freq_to_util(state.policy(), *threshold as u32),
                TARGET_LOAD,
                100,
            ) as i32;
        }
    });
    Ok(())
}

fn store_zones(state: State<'_>, input: &CStr) -> Result {
    let mut text = [0; 1024];
    let input = input.to_bytes_with_nul();
    let buffer = text.get_mut(..input.len()).ok_or(EINVAL)?;
    buffer.copy_from_slice(input);
    let _mutex = TARGET_LOAD_LOCK.lock()?;
    let mut values = [0i32; ZONES * 2];
    let mut count = 0;
    tokens(
        buffer,
        |byte| byte == b' ',
        |token| {
            let value = values.get_mut(count).ok_or(EINVAL)?;
            *value = parse::decimal_uint(token).map_err(|_| EINVAL)? as i32;
            count += 1;
            Ok(())
        },
    )?;
    let values = values.get(..count).ok_or(EINVAL)?;
    if count & 1 != 0
        || values
            .iter()
            .skip(1)
            .step_by(2)
            .any(|pct| !(1..=100).contains(pct))
    {
        return Err(EINVAL);
    }
    let cluster = lunar::cpu::PossibleCpu::new(state.policy().cpu())
        .and_then(ffi::cluster)
        .ok_or(EINVAL)?;
    {
        let _guard = state.lock_irq();
        reset_zones(state);
    }
    for (index, pair) in values.chunks_exact(2).enumerate() {
        if let [threshold, pct] = pair {
            state.tunables().set_zone_pct(index, *threshold, *pct);
        }
    }
    {
        let _guard = state.lock_irq();
        inflate(state);
    }
    set_zone_initialized(cluster.id());
    Ok(())
}

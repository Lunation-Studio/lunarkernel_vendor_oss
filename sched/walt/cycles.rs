// SPDX-License-Identifier: GPL-2.0-only

//! Estimates CPU cycles from the clock and the last reported frequency.
#![deny(unsafe_code)]
use lunar::cpu::PossibleCpu;

use crate::ffi::cycles::{
    self,
    Transition, //
};

const SCALE_BITS: u32 = 20;

fn multiplier(freq_khz: u32) -> u32 {
    let first = (freq_khz << cycles::CAPACITY_SHIFT) / 1000;
    (first << cycles::CAPACITY_SHIFT) / 1000
}

#[inline(always)]
fn elapsed_cycles(now: u64, last: u64, multiplier: u32) -> u64 {
    now.wrapping_sub(last).wrapping_mul(u64::from(multiplier)) >> SCALE_BITS
}

#[inline(always)]
pub(crate) fn read(cpu: PossibleCpu, now: u64) -> u64 {
    let state = cycles::slot(cpu).read();
    state
        .cycles()
        .wrapping_add(elapsed_cycles(now, state.last(), state.multiplier()))
}

pub(crate) fn transition(policy: Transition<'_>) {
    let now = cycles::clock();
    for cpu in policy.related_cpus() {
        let slot = cycles::slot(cpu);
        {
            let state = slot.write();
            let accrued = elapsed_cycles(now, state.last(), state.multiplier());
            state.set(state.cycles().wrapping_add(accrued), now);
        }
        slot.set_frequency(policy.frequency());
    }

    let multiplier = multiplier(policy.frequency());
    for cpu in policy.related_cpus() {
        cycles::slot(cpu).set_multiplier(multiplier);
    }
}

pub(crate) fn init() {
    for cpu in cycles::possible_cpus() {
        let slot = cycles::slot(cpu);
        slot.init_lock();
        let frequency = cycles::quick_get(cpu);
        slot.set_frequency(frequency);
        slot.reset();
        slot.set_multiplier(multiplier(frequency));
    }
    cycles::publish_counter();
    cycles::register_transition();
}

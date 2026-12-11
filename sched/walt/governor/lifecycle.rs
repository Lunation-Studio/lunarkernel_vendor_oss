// SPDX-License-Identifier: GPL-2.0-only

//! Initializing, starting and stopping the WALT governor on a policy.
#![deny(unsafe_code)]

use super::*;

pub(crate) fn init(policy: Policy<'_>) -> Result {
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

pub(crate) fn start(attached: &Attached<'_>) {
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

pub(crate) fn stop(attached: &Attached<'_>) {
    for cpu in mask_cpus(attached.state().policy().cpus()) {
        attached.remove(cpu);
    }
    attached.drain();
    set_disabled(true);
}

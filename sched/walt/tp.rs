// SPDX-License-Identifier: GPL-2.0-only

//! Trace probes that `sched_enable_tp` attaches at run time: PMU counter deltas at each context
//! switch and the root domain span when it becomes overutilized.
#![deny(unsafe_code)]
use core::sync::atomic::{
    AtomicU32,
    AtomicU64,
    Ordering::Relaxed, //
};
use lunar::{
    cpu::PossibleCpu,
    prelude::*,
    sched::RootDomain,
    sync::StaticMutex,
    sysctl::Request,
    task::Task,
    vendor_hook::Registration, //
};

use crate::ffi::{
    possible_cpus,
    tp, //
};

const NSEC_PER_SEC: u64 = lunar::time::NSEC_PER_SEC as u64;

/// The `old_pid` of a CPU that has not switched since the probe was attached (C -1).
const NO_PID: u32 = u32::MAX;

/// The attached probes, under the proc handler's mutex.
struct Events {
    overutilized: Option<Registration<sched_overutilized_tp::Hook>>,
    switch: Option<Registration<sched_switch::Hook>>,
}

static EVENTS: StaticMutex<Events> = StaticMutex::new(Events {
    overutilized: None,
    switch: None,
});

/// The data of both probes, which need none (C NULL).
static PROBE: () = ();

lunar::per_cpu! {
    OLD_PID {
        type: AtomicU32,
        init: AtomicU32::new(0),
    },
    HOTPLUG {
        type: AtomicU32,
        init: AtomicU32::new(0),
    },
    PREV_TIME {
        type: AtomicU64,
        init: AtomicU64::new(0),
    },
}

/// Initializes the proc handler's mutex before the table is registered.
pub(crate) fn init() -> Result {
    EVENTS.init(c"sched_dynamic_tp_handler")
}

pub(crate) fn sched_dynamic_tp_handler(request: &mut Request<'_>) -> Result {
    let mut events = EVENTS.lock()?;
    let old = tp::enabled();
    request.parse()?;
    if !request.is_write() || old == tp::enabled() {
        return Ok(());
    }
    if tp::enabled() != 0 {
        register(&mut events);
    } else {
        unregister(&mut events);
    }
    Ok(())
}

fn register(events: &mut Events) {
    events.overutilized = sched_overutilized_tp::register(&PROBE).ok();
    for cpu in possible_cpus() {
        OLD_PID.on(cpu).store(NO_PID, Relaxed);
    }
    if tp::cpuhp_setup() >= 0 {
        events.switch = sched_switch::register(&PROBE).ok();
    }
}

fn unregister(events: &mut Events) {
    events.overutilized = None;
    events.switch = None;
    tp::cpuhp_remove();
}

/// The hotplug startup of a CPU: its counters restart from the next switch.
pub(crate) fn cpu_coming_up(cpu: PossibleCpu) {
    HOTPLUG.on(cpu).store(1, Relaxed);
}

fn setup_prev_counts(cpu: PossibleCpu, enabled: u32) {
    if enabled & tp::CYCLE_COUNTER != 0 {
        tp::save_ccnt(cpu);
    }
    for index in 0..tp::L1_COUNTERS {
        if enabled & (1 << index) != 0 {
            tp::save_l1(cpu, index);
        }
    }
}

/// `trace_sched_switch(bool preempt, struct task_struct *prev, struct task_struct *next,
/// unsigned int prev_state)`, from `__schedule()` with interrupts off and the runqueue lock held.
#[lunar::hook(sched_switch)]
fn sched_switch(_data: &(), preempt: bool, prev: &Task, next: &Task, _state: u32) {
    let Some(cpu) = PossibleCpu::new(next.cpu()) else {
        return;
    };
    if !tp::ctrs_enabled() {
        return;
    }
    let current_pid = next.pid();
    if OLD_PID.on(cpu).load(Relaxed) != NO_PID {
        let enabled = tp::read_cntenset();
        tp::save_cntenset(cpu, enabled);
        // Stop the enabled counters while they are sampled.
        tp::write_cntenclr(enabled);
        let hotplug = HOTPLUG.on(cpu);
        if hotplug.load(Relaxed) == 1 {
            hotplug.store(0, Relaxed);
            setup_prev_counts(cpu, enabled);
        } else {
            tp::trace_switch(preempt, prev, next);
            let now = tp::clock();
            let prev_time = PREV_TIME.on(cpu);
            if now.wrapping_sub(prev_time.load(Relaxed)) > NSEC_PER_SEC {
                tp::trace_config(cpu);
                prev_time.store(now, Relaxed);
            }
        }
        tp::write_cntenset(enabled);
    }
    OLD_PID.on(cpu).store(current_pid as u32, Relaxed);
}

/// `sched_overutilized_tp(struct root_domain *rd, bool overutilized)`.
#[lunar::hook(sched_overutilized_tp)]
fn sched_overutilized_tp(_data: &(), rd: &RootDomain, overutilized: bool) {
    tp::trace_overutilized(rd, overutilized);
}

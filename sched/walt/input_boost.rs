// SPDX-License-Identifier: GPL-2.0-only

//! Raises the CPU frequency floors and sched_boost for a while after touch and key input.
#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    AtomicU64,
    Ordering::Relaxed, //
};

use crate::ffi::input_boost::{
    self as platform,
    HotplugRead,
    OnlineMask,
    Policy, //
};

/// The shortest time between two boosts, in microseconds.
const MIN_INPUT_INTERVAL: u64 = 150 * 1000;

static SCHED_BOOST_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_INPUT_TIME: AtomicU64 = AtomicU64::new(0);

fn boost_adjust_notify(policy: &Policy) {
    let cpu = policy.cpu();
    let ib_min = platform::boost_min(cpu);
    policy.debug_before(ib_min);
    if platform::update_request(cpu, ib_min) < 0 {
        platform::update_error(ib_min);
    }
    policy.debug_after();
}

/// Re-evaluates the policy of each online CPU once, under the CPU hotplug read lock.
fn update_policy_online() {
    let hotplug = HotplugRead::lock();
    let mut online = OnlineMask::new(&hotplug);
    let mut next = 0;
    while let Some(cpu) = online.next(next) {
        let Some(policy) = Policy::get(cpu) else {
            platform::policy_error(c"update_policy_online", cpu);
            return;
        };
        online.drop_related(&policy);
        boost_adjust_notify(&policy);
        drop(policy);
        next = cpu.wrapping_add(1);
    }
}

pub(crate) fn remove() {
    platform::debug_reset();
    for cpu in platform::possible_cpus() {
        platform::set_boost_min(cpu, 0);
    }

    update_policy_online();
    platform::report(0);
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    platform::oem_reset();

    if SCHED_BOOST_ACTIVE.load(Relaxed) {
        // As in the C, the message reports a disable that succeeded.
        if platform::sched_set_boost(0) == 0 {
            platform::boost_error(false);
        }
        SCHED_BOOST_ACTIVE.store(false, Relaxed);
    }
}

pub(crate) fn boost() {
    platform::cancel_rem_sync();
    if SCHED_BOOST_ACTIVE.load(Relaxed) {
        platform::sched_set_boost(0);
        SCHED_BOOST_ACTIVE.store(false, Relaxed);
    }

    platform::debug_set();
    let mut floor = 0;
    for cpu in platform::possible_cpus() {
        let min = platform::boost_freq(cpu);
        platform::set_boost_min(cpu, min);
        floor = floor.max(min);
    }
    // Snapshot the boost type and duration before updating the policies.
    let (boost, ms) = platform::boost_params();

    update_policy_online();
    platform::report(floor);

    // Scheduler boost moves the tasks to the big cluster.
    if boost != 0 {
        if platform::sched_set_boost(boost as i32) != 0 {
            platform::boost_error(true);
        } else {
            SCHED_BOOST_ACTIVE.store(true, Relaxed);
        }
    }

    platform::queue_rem(ms);
}

/// Runs in atomic context, from the input core; it only queues the boost work.
fn on_input(ty: u32, code: u32, value: i32) {
    let _ = (ty, code, value);
    #[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
    if !platform::possible_cpus().any(|cpu| platform::boost_freq(cpu) > 0) {
        return;
    }

    let now = platform::now_us();
    if now.wrapping_sub(LAST_INPUT_TIME.load(Relaxed)) < MIN_INPUT_INTERVAL {
        return;
    }

    if platform::boost_pending() {
        return;
    }

    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    if !platform::oem_select(ty, code) {
        return;
    }

    platform::queue_boost();
    LAST_INPUT_TIME.store(platform::now_us(), Relaxed);
}

pub(crate) fn init() -> i32 {
    if !platform::alloc_queue() {
        return -platform::EFAULT;
    }

    platform::init_work();

    for cpu in platform::possible_cpus() {
        let Some(policy) = Policy::get(cpu.id()) else {
            platform::policy_error(c"input_boost_init", cpu.id());
            return -platform::ESRCH;
        };
        let ret = policy.add_request(cpu);
        if ret < 0 {
            platform::add_error(ret);
            return ret;
        }
    }

    // As in the C, a failed registration still reports success.
    if let Ok(registration) = INPUT.register() {
        core::mem::forget(registration);
    }
    0
}

lunar::input_handler! {
    INPUT {
        name: c"input-boost",
        handle: c"cpufreq",
        event: on_input,
        touchscreen {
            evbit: [EV_ABS],
            absbit: [ABS_MT_POSITION_X, ABS_MT_POSITION_Y],
        },
        touchpad {
            keybit: [BTN_TOUCH],
            absbit: [ABS_X, ABS_Y],
        },
        keypad {
            evbit: [EV_KEY],
        },
    },
}

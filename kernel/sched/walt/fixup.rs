// SPDX-License-Identifier: GPL-2.0-only

//! Sched-lib sysfs overrides and frequent-yielder accounting.
#![deny(unsafe_code)]

use crate::ffi::fixup::{
    self as state,
    YieldTask, //
};
use kernel::prelude::*;
use lunar::ffi::c_long;

const APP_MATCH: u8 = 1 << 7;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|segment| segment == needle)
}

fn trim_start(token: &[u8]) -> &[u8] {
    let start = token
        .iter()
        .position(|byte| !matches!(byte, 9..=13 | b' ' | 0xa0));
    start
        .and_then(|start| token.get(start..))
        .unwrap_or_default()
}

fn matches_lib_app() -> bool {
    if !state::LIB_NAME.configured() {
        return false;
    }
    let Ok(mut names) = KBox::new([0; state::LIB_PATH_LENGTH], GFP_KERNEL) else {
        return false;
    };
    let Some(task) = state::TaskRef::lookup_current_pid() else {
        return false;
    };
    if task.lib_state() & state::LIB_UPDATE_CNT_MAX == state::lib_update_count() {
        drop(names);
        return task.lib_state() & APP_MATCH != 0;
    }

    let found = task.executable_paths(|path| {
        let names = state::LIB_NAME.copy_to(&mut names);
        names
            .split(|byte| *byte == b',')
            .any(|name| contains(path, trim_start(name)))
    });
    task.set_lib_state(if found { APP_MATCH } else { 0 });
    task.set_lib_state(task.lib_state() | state::lib_update_count());
    drop(task);
    found
}

pub(crate) fn is_sched_lib_task() -> bool {
    if !state::LIB_TASK.configured() {
        return false;
    }
    let comm = state::current_comm();
    let mut name = [0; state::LIB_PATH_LENGTH];
    contains(state::terminated(&comm), state::LIB_TASK.copy_to(&mut name))
}

pub(crate) fn max_freq(cpu: u32) -> Option<u32> {
    if state::cached_freq() == 0
        || cpu >= u64::BITS
        || (1u64 << cpu) & u64::from(state::mask_force()) == 0
    {
        return None;
    }
    (matches_lib_app() || is_sched_lib_task()).then(|| state::cached_freq() << 1)
}

pub(crate) fn capacity(cpu: i32) -> Option<usize> {
    if state::lib_capacity() == 0 {
        return None;
    }
    ((matches_lib_app() || is_sched_lib_task())
        && cpu < state::lib_capacity()
        && !state::keeps_pipeline_capacity(cpu))
    .then_some(100)
}

#[inline(always)]
pub(crate) fn account_yields(wallclock: u64) {
    let start = state::window_start();
    let delta = wallclock.wrapping_sub(start);
    if delta <= state::WINDOW_NS {
        return;
    }
    let mut wake = state::WAKE_THRESHOLD;
    let mut sleep = state::SLEEP_THRESHOLD;
    if delta > state::WINDOW_NS + state::GRACE_NS {
        wake = (delta.wrapping_mul(u64::from(wake)) / state::WINDOW_NS) as u32;
        sleep = (delta.wrapping_mul(u64::from(sleep)) / state::WINDOW_NS) as u32;
    }

    let high_util = !state::force_yielder() && state::any_large_above_util_threshold(200);
    let yields = state::yield_count();
    let sleeps = state::sleep_count();
    let windows = if !high_util && (yields >= wake || sleeps >= sleep / 2) {
        let mut windows = state::contiguous_windows();
        if windows < state::MIN_WINDOWS {
            windows = windows.wrapping_add(1);
            state::set_contiguous_windows(windows);
        }
        windows
    } else {
        state::set_contiguous_windows(0);
        0
    };

    state::trace_account_yields(wallclock, start, windows, yields, wake, sleeps, sleep);
    state::rollover(wallclock);
}

fn frame_time() -> u64 {
    let frame = state::frame_size();
    if frame != 0 {
        return frame;
    }
    let window = state::ravg_window();
    if window <= state::RAVG_8MS {
        state::FRAME_120
    } else if window == state::RAVG_12MS {
        state::FRAME_90
    } else if window >= state::RAVG_16MS {
        state::FRAME_60
    } else {
        0
    }
}

fn sleep(task: &YieldTask<'_>) {
    state::count_yield_to_sleep();
    task.set_count(task.count() | state::INDUCED_SLEEP);
    state::count_sleep();
    state::sleep_interruptible(state::SLEEP_USEC as _);
}

#[cold]
fn inject_sleep(task: &YieldTask<'_>) {
    let Some(now) = task.update_rq_clock_if_forced() else {
        sleep(task);
        return;
    };

    let last = task.timestamp();
    if now > last.wrapping_add(state::MIN_INTERVAL) {
        let frame = frame_time();
        let delta = now.wrapping_sub(last);
        task.set_sleep_budget(0);
        if frame > delta.wrapping_add(state::HEADROOM) {
            let ns = frame.wrapping_sub(delta).wrapping_sub(state::HEADROOM);
            task.set_sleep_budget(ns / 1000);
        }
    }
    task.set_timestamp(now);
    if task.sleep_budget() >= state::SLEEP_USEC {
        sleep(task);
        task.set_sleep_budget(task.sleep_budget().wrapping_sub(state::SLEEP_USEC));
    }
}

#[inline(always)]
pub(crate) fn before_yield(task: &YieldTask<'_>, skip: &mut c_long) {
    if state::force_yielder() && state::pipeline_in_progress() && task.pipeline_low_latency() {
        *skip = 1;
        inject_sleep(task);
        return;
    }

    let count = task.count();
    if count & state::COUNT_MASK >= state::MAX_TASK_COUNT {
        state::count_yield();
        if state::contiguous_windows() >= state::MIN_WINDOWS {
            *skip = 1;
            inject_sleep(task);
        }
    } else {
        task.set_count(count.wrapping_add(1));
    }
}

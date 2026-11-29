// SPDX-License-Identifier: GPL-2.0-only

//! The original C tracepoints, with their original disabled branch sites.
#![allow(unsafe_code)]

use super::{
    b,
    c, //
};
use core::ptr::addr_of_mut;

#[cfg(CONFIG_TRACEPOINTS)]
extern "C" {
    static __tracepoint_core_ctl_eval_need: b::tracepoint;
    static __tracepoint_core_ctl_notif_data: b::tracepoint;
    static __tracepoint_core_ctl_sbt: b::tracepoint;
    static __tracepoint_core_ctl_set_boost: b::tracepoint;
    static __tracepoint_core_ctl_update_nr_need: b::tracepoint;
}

macro_rules! enabled {
    ($event:ident) => {{
        #[cfg(CONFIG_TRACEPOINTS)]
        {
            cfg!(CONFIG_LOCKDEP)
                || lunar::jump_label::static_branch_unlikely!($event, b::tracepoint, key)
        }
        #[cfg(not(CONFIG_TRACEPOINTS))]
        false
    }};
}

#[inline(always)]
pub(crate) fn trace_eval(
    cpu: u32,
    last: u32,
    need: u32,
    active: u32,
    now: bool,
    possible: bool,
    timestamp: i64,
) {
    // SAFETY: The static key and trace function refer to the same original event and
    // the event copies these scalars synchronously under state_lock.
    unsafe {
        if enabled!(__tracepoint_core_ctl_eval_need) {
            c::rust_do_trace_core_ctl_eval_need(
                cpu,
                last,
                need,
                active,
                u32::from(now),
                u32::from(possible),
                u32::from(now && possible),
                timestamp,
            );
        }
    }
}

#[inline(always)]
pub(crate) fn trace_need(
    cpu: i32,
    need: i32,
    misfit: i32,
    nrrun: i32,
    min_misfit: u32,
    max: i32,
    strict: i32,
    assist: i32,
    misfit_assist: i32,
    nr_assist: i32,
    busy: i32,
    min_assist: u32,
) {
    // SAFETY: The original tracepoint consumes the scalar window samples synchronously.
    unsafe {
        if enabled!(__tracepoint_core_ctl_update_nr_need) {
            c::rust_do_trace_core_ctl_update_nr_need(
                cpu,
                need,
                misfit,
                nrrun,
                min_misfit,
                max,
                strict,
                assist,
                misfit_assist,
                nr_assist,
                busy,
                min_assist,
            );
        }
    }
}

#[inline(always)]
pub(crate) fn trace_notifier(data: &mut c::core_ctl_notif_data) {
    // SAFETY: The tracepoint borrows the arrays for this call only, before the notifier chain.
    unsafe {
        if enabled!(__tracepoint_core_ctl_notif_data) {
            c::rust_do_trace_core_ctl_notif_data(
                data.nr_big,
                data.coloc_load_pct,
                data.ta_util_pct.as_mut_ptr(),
                data.cur_cap_pct.as_mut_ptr(),
            );
        }
    }
}

#[inline(always)]
pub(crate) fn trace_boost(count: u32, result: i32) {
    // SAFETY: The original tracepoint consumes these scalars synchronously.
    unsafe {
        if enabled!(__tracepoint_core_ctl_set_boost) {
            c::rust_do_trace_core_ctl_set_boost(count, result);
        }
    }
}

#[inline(always)]
pub(crate) fn trace_sbt(previous: bool, now: bool, windows: i32, prime: i32) {
    // SAFETY: The tracepoint gets the same permanent C mask as before and copies its value.
    unsafe {
        if enabled!(__tracepoint_core_ctl_sbt) {
            c::rust_do_trace_core_ctl_sbt(
                addr_of_mut!(c::cpus_for_sbt_pause),
                previous,
                now,
                windows,
                prime,
            );
        }
    }
}

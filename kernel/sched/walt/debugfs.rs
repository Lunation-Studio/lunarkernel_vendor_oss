// SPDX-License-Identifier: GPL-2.0-only

//! Debugfs snapshots of WALT's yield and smart-frequency counters.
#![deny(unsafe_code)]

mod core_ctl;
mod ffi;
mod fixup;
mod governor;
mod midpoint;
#[path = "debugfs_output.rs"]
mod output;
mod sched_avg;
mod sysctl;
mod walt_cycles;

use ffi::{
    ReadAt,
    ReadBytes, //
};

struct Counters;

impl ReadBytes for Counters {
    fn read(destination: ReadAt<'_>) -> isize {
        output::read_counters(ffi::yield_total(), ffi::yields_to_sleep(), |bytes| {
            destination.copy_from(bytes)
        })
    }
}

struct SmartFreqStatus;

impl ReadBytes for SmartFreqStatus {
    fn read(destination: ReadAt<'_>) -> isize {
        output::read_smart_freq(ffi::active_reasons(), |bytes| destination.copy_from(bytes))
    }
}

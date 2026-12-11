// SPDX-License-Identifier: GPL-2.0-only

//! Debugfs snapshots of WALT's yield and smart-frequency counters.
#![deny(unsafe_code)]

use ffi::{
    ReadAt,
    ReadBytes,
    THIS_MODULE, //
};

mod ffi;

mod avg;
mod boost;
mod cfs;
mod config;
mod core_ctl;
mod cycle_counter;
mod cycles;
mod debugfs;
mod fixup;
mod governor;
mod halt;
mod input_boost;
mod lb;
mod midpoint;
mod mvp;
mod policy;
mod rt;
mod smart_freq;
mod storage_lb;
mod sysctl;
mod tp;

const __LOG_PREFIX: &[u8] = b"sched_walt\0";

struct Counters;

impl ReadBytes for Counters {
    fn read(destination: ReadAt<'_>) -> isize {
        debugfs::read_counters(ffi::yield_total(), ffi::yields_to_sleep(), |bytes| {
            destination.copy_from(bytes)
        })
    }
}

struct SmartFreqStatus;

impl ReadBytes for SmartFreqStatus {
    fn read(destination: ReadAt<'_>) -> isize {
        debugfs::read_smart_freq(ffi::active_reasons(), |bytes| destination.copy_from(bytes))
    }
}

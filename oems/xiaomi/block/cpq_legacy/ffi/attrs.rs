// SPDX-License-Identifier: GPL-2.0-only
//! Elevator attributes in stock table order. Expiry values are stored in ticks.

use super::{
    bindings,
    Ctx, //
};
use core::sync::atomic::{
    AtomicI32,
    Ordering::Relaxed, //
};
use lunar::prelude::*;

pub(super) const READ: usize = 0;
pub(super) const WRITE: usize = 1;
pub(super) const STARVED: usize = 2;
pub(super) const FRONT: usize = 3;
pub(super) const DEPTH: usize = 4;
pub(super) const BATCH: usize = 5;
pub(super) const AGING: usize = 6;
pub(super) const FORE: usize = 7;
pub(super) const BACK: usize = 8;
pub(super) const LOG: usize = 9;
pub(super) const SLICE: usize = 10;
pub(super) const THRESHOLD: usize = 11;

pub(super) struct Settings([AtomicI32; 12]);

fn ticks(ms: i32) -> i32 {
    // SAFETY: The kernel accepts all unsigned milliseconds.
    unsafe { bindings::__msecs_to_jiffies(ms as u32) as i32 }
}

impl Settings {
    pub(super) fn new() -> Self {
        Self(
            [
                ticks(500),
                ticks(5000),
                2,
                1,
                1,
                16,
                ticks(10000),
                4000,
                1000,
                0,
                1,
                8,
            ]
            .map(AtomicI32::new),
        )
    }

    pub(super) fn get(&self, index: usize) -> i32 {
        self.0[index].load(Relaxed)
    }

    pub(super) fn update_depth(&self, depth: u32) {
        self.0[DEPTH].store(depth as i32, Relaxed);
    }
}

struct Attrs;

impl lunar::sysfs::ElevatorAttrs for Attrs {
    fn show(
        elevator: &lunar::sysfs::Elevator,
        id: u32,
        output: &mut lunar::sysfs::SysfsBuf<'_>,
    ) -> Result<usize> {
        // SAFETY: Core pins the context and only registers this table for Ops.
        let settings = &unsafe { Ctx::from_sysfs(elevator) }.data().settings;
        let index = id as usize;
        let value = settings.0.get(index).ok_or(EINVAL)?.load(Relaxed);
        let shown = match index {
            // SAFETY: This mirrors stock's unsigned conversion and signed decimal display.
            READ | WRITE | AGING => unsafe { bindings::jiffies_to_msecs(value as _) as i32 },
            _ => value,
        };
        output.write_fmt(format_args!("{}\n", shown))
    }

    fn store(elevator: &lunar::sysfs::Elevator, id: u32, bytes: &[u8]) -> Result<usize> {
        // SAFETY: The elevator sysfs pin retains this queue throughout store.
        let settings = &unsafe { Ctx::from_sysfs(elevator) }.data().settings;
        let index = id as usize;
        let input = lunar::parse::Input::new(bytes)?;
        let value = lunar::parse::kstrtoint(input.cstr(), 0)?;
        let stored = match index {
            READ | WRITE | AGING => ticks(value.max(0)),
            STARVED => value,
            FRONT => value.clamp(0, 1),
            DEPTH => value.max(1),
            _ => value.max(0),
        };
        settings.0.get(index).ok_or(EINVAL)?.store(stored, Relaxed);
        Ok(bytes.len())
    }
}

pub(super) fn table() -> *mut bindings::elv_fs_entry {
    ATTRS.0.as_ptr().cast_mut()
}

lunar::elevator_attrs! { static ATTRS as "cpq_attrs" for Attrs {
    read_expire: 0, write_expire: 1, writes_starved: 2, front_merges: 3,
    async_depth: 4, fifo_batch: 5, prio_aging_expire: 6, fore_timeout: 7,
    back_timeout: 8, cpq_log: 9, slice_idle: 10, io_threshold: 11,
} }

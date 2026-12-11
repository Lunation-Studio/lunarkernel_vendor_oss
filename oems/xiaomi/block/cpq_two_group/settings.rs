// SPDX-License-Identifier: GPL-2.0-only
//! Elevator settings in stock attribute table order. Expiry values are stored in ticks.

use core::sync::atomic::{
    AtomicI32,
    Ordering::Relaxed, //
};
use lunar::prelude::*;

use crate::ffi;

pub(crate) const READ: usize = 0;
pub(crate) const WRITE: usize = 1;
pub(crate) const STARVED: usize = 2;
pub(crate) const FRONT: usize = 3;
pub(crate) const DEPTH: usize = 4;
pub(crate) const BATCH: usize = 5;
pub(crate) const AGING: usize = 6;
pub(crate) const FORE: usize = 7;
pub(crate) const BACK: usize = 8;
pub(crate) const LOG: usize = 9;
pub(crate) const SLICE: usize = 10;
pub(crate) const THRESHOLD: usize = 11;

pub(crate) struct Settings([AtomicI32; 12]);

impl Settings {
    pub(crate) fn new() -> Self {
        Self(
            [
                ffi::ticks(500),
                ffi::ticks(5000),
                2,
                1,
                1,
                16,
                ffi::ticks(10000),
                4000,
                1000,
                0,
                1,
                8,
            ]
            .map(AtomicI32::new),
        )
    }

    pub(crate) fn get(&self, index: usize) -> i32 {
        self.0[index].load(Relaxed)
    }

    pub(crate) fn update_depth(&self, depth: u32) {
        self.0[DEPTH].store(depth as i32, Relaxed);
    }

    /// The value that the attribute `index` shows.
    pub(crate) fn show(&self, index: usize) -> Result<i32> {
        let value = self.0.get(index).ok_or(EINVAL)?.load(Relaxed);
        Ok(match index {
            READ | WRITE | AGING => ffi::msecs(value),
            _ => value,
        })
    }

    /// Stores a value written to the attribute `index`, clamped as stock does.
    pub(crate) fn store(&self, index: usize, value: i32) -> Result {
        let stored = match index {
            READ | WRITE | AGING => ffi::ticks(value.max(0)),
            STARVED => value,
            FRONT => value.clamp(0, 1),
            DEPTH => value.max(1),
            _ => value.max(0),
        };
        self.0.get(index).ok_or(EINVAL)?.store(stored, Relaxed);
        Ok(())
    }
}

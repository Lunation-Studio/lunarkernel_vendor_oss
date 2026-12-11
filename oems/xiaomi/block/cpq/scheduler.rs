// SPDX-License-Identifier: GPL-2.0
//! CPQ elevator tunables and the request rules that read no kernel state.

use core::sync::atomic::{
    AtomicI32,
    AtomicU32,
    AtomicU64,
    Ordering::Relaxed, //
};

use lunar::prelude::*;

use crate::{
    ffi,
    LEVELS, //
};

/// The elevator attributes of one queue. Expiry and aging values are stored in ticks. Budget
/// updates take the queue lock, which dispatch holds while it reads them.
pub(crate) struct Tunables {
    pub(crate) expire: [AtomicI32; 2],
    pub(crate) fifo_batch: AtomicI32,
    pub(crate) writes_starved: AtomicI32,
    pub(crate) front_merges: AtomicI32,
    pub(crate) async_depth: AtomicU32,
    pub(crate) aging: [AtomicU64; LEVELS],
    pub(crate) budget: [AtomicU32; LEVELS],
    pub(crate) depth_pct: [AtomicU32; LEVELS],
    pub(crate) log: AtomicI32,
}

impl Tunables {
    pub(crate) const fn new() -> Self {
        Self {
            expire: [AtomicI32::new(1), AtomicI32::new(2)],
            fifo_batch: AtomicI32::new(16),
            writes_starved: AtomicI32::new(2),
            front_merges: AtomicI32::new(1),
            async_depth: AtomicU32::new(0),
            aging: [
                AtomicU64::new(1),
                AtomicU64::new(2),
                AtomicU64::new(4),
                AtomicU64::new(8),
                AtomicU64::new(16),
            ],
            budget: [
                AtomicU32::new(8),
                AtomicU32::new(4),
                AtomicU32::new(2),
                AtomicU32::new(1),
                AtomicU32::new(1),
            ],
            depth_pct: [
                AtomicU32::new(100),
                AtomicU32::new(100),
                AtomicU32::new(100),
                AtomicU32::new(75),
                AtomicU32::new(50),
            ],
            log: AtomicI32::new(0),
        }
    }

    /// Shows the attribute `id` of `CPQ_ATTRS`.
    pub(crate) fn show(&self, id: u32, output: &mut lunar::sysfs::SysfsBuf<'_>) -> Result<usize> {
        let value = match id {
            0 | 1 => {
                (ffi::ticks_to_ms(self.expire[id as usize].load(Relaxed) as i64 as u64)) as i32
            }
            2 => self.writes_starved.load(Relaxed),
            3 => self.front_merges.load(Relaxed),
            4 => self.async_depth.load(Relaxed) as i32,
            5 => self.fifo_batch.load(Relaxed),
            9 => self.log.load(Relaxed),
            6..=8 => {
                let mut values = [0; LEVELS];
                for (n, value) in values.iter_mut().enumerate() {
                    *value = match id {
                        6 => ffi::ticks_to_ms(self.aging[n].load(Relaxed)),
                        7 => self.budget[n].load(Relaxed),
                        _ => self.depth_pct[n].load(Relaxed),
                    };
                }
                return output.write_fmt(format_args!(
                    "{},{},{},{},{}\n",
                    values[0], values[1], values[2], values[3], values[4]
                ));
            }
            _ => return Err(EINVAL),
        };
        output.write_fmt(format_args!("{}\n", value))
    }

    /// Stores the attribute `id` of `CPQ_ATTRS`; `locked` runs the budget update under the
    /// queue lock.
    pub(crate) fn store(
        &self,
        id: u32,
        bytes: &[u8],
        locked: impl FnOnce(&dyn Fn()),
    ) -> Result<usize> {
        let count = bytes.len();
        let input = lunar::parse::Input::new(bytes)?;
        if (6..=8).contains(&id) {
            let mut values = [0; LEVELS];
            if lunar::parse::sscanf_u32_five(input.cstr(), &mut values) != 5
                || (id == 7 && values.contains(&0))
                || (id == 8 && values.iter().any(|value| *value > 100))
            {
                return Err(EINVAL);
            }
            if id == 7 {
                locked(&|| {
                    for (budget, value) in self.budget.iter().zip(values) {
                        budget.store(value, Relaxed);
                    }
                });
            } else {
                // Deviation: atomic elements remove data races. Separate stores
                // preserve the stock mixed-generation array visibility.
                for (n, value) in values.into_iter().enumerate() {
                    if id == 6 {
                        self.aging[n].store(ffi::ms_to_ticks(value), Relaxed);
                    } else {
                        self.depth_pct[n].store(value, Relaxed);
                    }
                }
            }
            return Ok(count);
        }
        let value = lunar::parse::kstrtoint(input.cstr(), 0)?;
        match id {
            0 | 1 => self.expire[id as usize]
                .store(ffi::ms_to_ticks(value.max(0) as u32) as i32, Relaxed),
            2 => self.writes_starved.store(value, Relaxed),
            3 => self.front_merges.store(i32::from(value > 0), Relaxed),
            4 => self.async_depth.store(value.max(1) as u32, Relaxed),
            5 => self.fifo_batch.store(value.max(0), Relaxed),
            9 => self.log.store(value.max(0), Relaxed),
            _ => return Err(EINVAL),
        }
        Ok(count)
    }

    /// The shallow depth of a new request of the given level, from the `async_depth` snapshot.
    pub(crate) fn depth(&self, depth: u32, level: usize) -> u32 {
        // Preserve u32 wrap, truncation to zero, and classify(NULL)'s missing L4.
        depth.wrapping_mul(self.depth_pct[level].load(Relaxed)) / 100
    }
}

/// Whether a request with these operation and request flags may join the merge hash.
pub(crate) fn hash_eligible(opf: u32, flags: u32) -> bool {
    let op = opf & 0xff;
    op & 0xfe != 0x22 && !matches!(op, 2 | 7 | 9) && opf & 0x64000 == 0 && flags & 0x100b == 0
}

/// Whether an allocation with these operation flags keeps the full tag depth.
pub(crate) fn depth_exempt(opf: u32) -> bool {
    opf & 1 == 0 && (opf & 0xff == 0 || opf & 0x60800 != 0)
}

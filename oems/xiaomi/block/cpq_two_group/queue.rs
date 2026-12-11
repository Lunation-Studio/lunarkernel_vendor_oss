// SPDX-License-Identifier: GPL-2.0-only
//! The queue policy: service selection and deadline batching, shared across hardware queues.

use core::cell::Cell;

const COST: [[u32; 8]; 2] = [
    [89, 107, 118, 124, 151, 167, 197, 291],
    [50, 54, 56, 61, 65, 86, 136, 168],
];

#[derive(Clone, Copy, Default, PartialEq)]
enum Expiration {
    #[default]
    Empty,
    Timeout,
    Preempted,
}

pub(crate) enum Timer {
    Keep,
    Arm,
    Cancel,
}

#[derive(Default)]
pub(crate) struct Service {
    current: Cell<usize>,
    cost: [Cell<u64>; 2],
    reason: [Cell<Expiration>; 2],
    waiting: Cell<bool>,
    may_idle: Cell<bool>,
}

impl Service {
    pub(crate) fn charge(&self, group: usize, dir: usize, bytes: u32) {
        let bucket = (u32::BITS - bytes.saturating_sub(1).leading_zeros()).saturating_sub(12);
        let cost = &self.cost[group];
        cost.set(
            cost.get()
                .wrapping_add(COST[dir][bucket.min(7) as usize].into()),
        );
        if group == 0 {
            self.may_idle.set(true);
        }
    }

    pub(crate) fn elapsed(&self) {
        self.waiting.set(false);
    }

    pub(crate) fn select(
        &self,
        has_work: impl Fn(usize) -> bool,
        timeouts: [u64; 2],
        pressure: bool,
    ) -> (usize, Timer) {
        let current = self.current.get();
        let other = current ^ 1;
        let reason = if self.cost[current].get() >= timeouts[current] {
            if !has_work(other) {
                return (current, Timer::Keep);
            }
            self.cost[current].set(0);
            Expiration::Timeout
        } else if !has_work(current) {
            if current == 0 {
                if self.waiting.get() {
                    return (current, Timer::Keep);
                }
                if pressure && self.may_idle.replace(false) {
                    self.waiting.set(true);
                    return (current, Timer::Arm);
                }
            }
            Expiration::Empty
        } else if current == 1 && has_work(0) && self.reason[0].get() == Expiration::Empty {
            Expiration::Preempted
        } else if current == 0 && self.waiting.replace(false) {
            return (current, Timer::Cancel);
        } else {
            return (current, Timer::Keep);
        };
        self.reason[current].set(reason);
        self.current.set(other);
        (other, Timer::Keep)
    }
}

pub(crate) struct Batch {
    pub(crate) direction: Cell<usize>,
    pub(crate) count: Cell<u32>,
    starved: Cell<u32>,
}

impl Batch {
    pub(crate) fn new() -> Self {
        Self {
            direction: Cell::new(1),
            count: Cell::new(0),
            starved: Cell::new(0),
        }
    }

    pub(crate) fn choose(&self, read: bool, write: bool, limit: i32) -> Option<usize> {
        if read && write {
            let old = self.starved.get();
            self.starved.set(old.wrapping_add(1));
            if old < limit as u32 {
                return Some(0);
            }
        } else if read {
            return Some(0);
        } else if !write {
            return None;
        }
        self.starved.set(0);
        Some(1)
    }
}

pub(crate) fn priority(ioprio: u16) -> usize {
    match ioprio >> 13 {
        1 => 0,
        3 => 2,
        _ => 1,
    }
}

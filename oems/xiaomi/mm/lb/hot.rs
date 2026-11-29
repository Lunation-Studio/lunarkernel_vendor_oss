// SPDX-License-Identifier: GPL-2.0-only

//! File-backed mapped-page snapshots and best-effort replay.

use core::fmt::Write;
use core::mem;
use lunar::prelude::*;

use super::ffi::{
    self,
    Identity,
    Mapping,
    Target,
    HOT, //
};
use super::{
    App,
    PAGE_SHIFT, //
};

const MAX_RECORDS: usize = 256;
const MAX_RANGES: usize = 4096;

pub(crate) struct Snapshot {
    ranges: KVVec<Mapping>,
    file_pages: u64,
    anon_pages: u64,
    limit: usize,
}

impl Snapshot {
    pub(crate) fn add(&mut self, range: Mapping, anon: bool) -> i32 {
        let pages = (range.end - range.addr) >> PAGE_SHIFT;
        if anon {
            self.anon_pages += pages;
            return 0;
        }
        if let Some(last) = self.ranges.last_mut() {
            if last.ino == range.ino
                && last.dev == range.dev
                && last.end == range.addr
                && last.pgoff + ((last.end - last.addr) >> PAGE_SHIFT) == range.pgoff
            {
                last.end = range.end;
                self.file_pages += pages;
                return 0;
            }
        }
        if self.ranges.len() >= self.limit || self.ranges.push_within_capacity(range).is_err() {
            return 1;
        }
        self.file_pages += pages;
        0
    }
}

struct Record {
    app: App,
    identity: Identity,
    snapshot: Snapshot,
    advised: u64,
    dead: bool,
}

#[derive(Clone, Copy, Default)]
struct Totals {
    snapshots: u64,
    replay: u64,
    errors: u64,
    by_ioctl: u64,
    by_lock: u64,
    elapsed: u64,
    locking: u64,
    advised: u64,
}

pub(crate) struct Hot {
    records: KVec<Record>,
    active: Option<(u32, Identity)>,
    cancelled: bool,
    stats: Totals,
}

impl Hot {
    pub(super) const EMPTY: Self = Self {
        records: KVec::new(),
        active: None,
        cancelled: false,
        stats: Totals {
            snapshots: 0,
            replay: 0,
            errors: 0,
            by_ioctl: 0,
            by_lock: 0,
            elapsed: 0,
            locking: 0,
            advised: 0,
        },
    };
}

pub(super) fn prepare() -> Result {
    let records = KVec::with_capacity(MAX_RECORDS, GFP_KERNEL)?;
    HOT.lock().records = records;
    Ok(())
}

pub(super) fn clear() {
    let records = mem::take(&mut HOT.lock().records);
    drop(records);
}

pub(super) fn mm_dead(mm: usize) {
    let mut state = HOT.lock();
    for record in state
        .records
        .iter_mut()
        .filter(|record| record.identity.mm == mm)
    {
        record.dead = true;
    }
}

pub(super) fn snapshot(app: App) -> Result {
    let options = ffi::options();
    let segment_limit = options.segments as usize;
    let app_limit = (options.apps as usize).min(MAX_RECORDS);
    if segment_limit == 0 || app_limit == 0 {
        return Err(ENOSPC);
    }
    let target = Target::get(app.pid, app.uid)?;
    let identity = target.identity();
    let limit = segment_limit.min(MAX_RANGES);
    let mut snapshot = Snapshot {
        ranges: KVVec::with_capacity(limit, GFP_KERNEL)?,
        file_pages: 0,
        anon_pages: 0,
        limit,
    };
    target.walk(&mut snapshot, options.mark_anon)?;
    let mut evicted = KVVec::with_capacity(MAX_RECORDS, GFP_KERNEL)?;
    {
        let mut state = HOT.lock();
        let mut used: usize = state
            .records
            .iter()
            .map(|record| record.snapshot.ranges.len())
            .sum();
        loop {
            let index = state
                .records
                .iter()
                .position(|record| record.dead || record.app.pid == app.pid);
            let index = index.or_else(|| {
                (state.records.len() >= app_limit || used + snapshot.ranges.len() > segment_limit)
                    .then_some(0)
            });
            let Some(index) = index else { break };
            let Ok(record) = state.records.remove(index) else {
                break;
            };
            used -= record.snapshot.ranges.len();
            let _ = evicted.push_within_capacity(record);
        }
        let record = Record {
            app,
            identity,
            snapshot,
            advised: 0,
            dead: false,
        };
        if let Err(error) = state.records.push_within_capacity(record) {
            drop(state);
            drop(error);
            return Err(ENOSPC);
        }
        state.stats.snapshots += 1;
    }
    Ok(())
}

pub(super) fn replay(app: App) -> Result {
    let options = ffi::options();
    let target = Target::get(app.pid, app.uid)?;
    let identity = target.identity();
    let mut ranges = KVVec::with_capacity(MAX_RANGES, GFP_KERNEL)?;
    {
        let mut state = HOT.lock();
        if state.active.is_some() {
            return Err(EBUSY);
        }
        let record = state
            .records
            .iter()
            .find(|record| !record.dead && record.identity == identity && record.app.pid == app.pid)
            .ok_or(ENOENT)?;
        for range in &record.snapshot.ranges {
            let _ = ranges.push_within_capacity(*range);
        }
        state.active = Some((app.pid, identity));
        state.cancelled = false;
    }

    let start = ffi::now();
    let mut locking = 0u64;
    let mut pages = 0u64;
    let mut lock_timeout = false;
    let mut cancelled = false;
    let lock_limit = if options.stop_lock {
        options.lock_us
    } else {
        u64::MAX
    };
    if options.fadvise {
        for range in &ranges {
            cancelled = HOT.lock().cancelled;
            if cancelled {
                break;
            }
            let mut elapsed = 0;
            let result = target.advise(range, lock_limit, &mut elapsed);
            locking = locking.saturating_add(elapsed);
            if result == ETIMEDOUT.to_errno() {
                lock_timeout = true;
                break;
            }
            if result > 0 {
                pages += (range.end - range.addr) >> PAGE_SHIFT;
            }
        }
    }
    let mut state = HOT.lock();
    if let Some(record) = state
        .records
        .iter_mut()
        .find(|record| record.identity == identity)
    {
        record.advised = pages;
    }
    state.active = None;
    state.stats.replay += 1;
    state.stats.by_lock += u64::from(lock_timeout);
    state.stats.by_ioctl += u64::from(cancelled);
    state.stats.elapsed = state
        .stats
        .elapsed
        .saturating_add(ffi::now().saturating_sub(start));
    state.stats.locking = state.stats.locking.saturating_add(locking);
    state.stats.advised = state.stats.advised.saturating_add(pages);
    Ok(())
}

pub(super) fn interrupt(app: App) -> Result {
    let target = Target::get(app.pid, app.uid)?;
    let identity = target.identity();
    let mut state = HOT.lock();
    if state.active == Some((app.pid, identity)) {
        state.cancelled = true;
    } else if !state
        .records
        .iter()
        .any(|record| !record.dead && record.identity == identity)
    {
        return Err(ENOENT);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Row {
    uid: u32,
    pid: u32,
    ranges: usize,
    anon_pages: u64,
    file_pages: u64,
    advised: u64,
    active: bool,
}

pub(super) fn show(out: &mut impl Write) -> Result {
    let mut rows = KVVec::with_capacity(MAX_RECORDS, GFP_KERNEL)?;
    let stats;
    {
        let state = HOT.lock();
        stats = state.stats;
        for record in state.records.iter().rev().filter(|record| !record.dead) {
            let _ = rows.push_within_capacity(Row {
                uid: record.app.uid,
                pid: record.app.pid,
                ranges: record.snapshot.ranges.len(),
                anon_pages: record.snapshot.anon_pages,
                file_pages: record.snapshot.file_pages,
                advised: record.advised,
                active: state.active == Some((record.app.pid, record.identity)),
            });
        }
    }
    let divider = "######################################################################";
    let average = stats.replay.max(1) * 1000;
    let ranges: usize = rows.iter().map(|row| row.ranges).sum();
    let _ = writeln!(
        out,
        "{divider}\nmin_swapin, time: 0, app: \nmax_swapin, time: 0, app: \n\
         avg time, rlock: {}, swapin: 0, fadvise: {}, total: {}, total count: {}\n\
         interrupt, by ioctl: {}, by rlock: {}, by swapin: 0\n\
         memory usage, pte_segment: {} ({}MB), pte_record: {} ({}MB)\n{divider}",
        stats.locking / average,
        stats.elapsed.saturating_sub(stats.locking) / average,
        stats.elapsed / average,
        stats.replay,
        stats.by_ioctl,
        stats.by_lock,
        ranges,
        (ranges * size_of::<Mapping>()) >> 20,
        rows.len(),
        (rows.len() * size_of::<Record>()) >> 20
    );
    // Stock skips the counter lines when the list is empty.
    if rows.is_empty() {
        let _ = writeln!(out, "g_hot_record_list_user0 is empty");
        return Ok(());
    }
    let _ = writeln!(
        out,
        "snapshot: {} prepage: {} err: {}",
        stats.snapshots, stats.replay, stats.errors
    );
    let anon: u64 = rows.iter().map(|row| row.anon_pages).sum();
    let file: u64 = rows.iter().map(|row| row.file_pages).sum();
    let _ = writeln!(
        out,
        "anon: {anon} pre_anon: 0 file: {file} pre_file: {}",
        stats.advised
    );
    for (index, row) in rows.iter().enumerate() {
        let _ =
            writeln!(
            out,
            "[{index}] uid:{} pid:{} , segs {} pages {} {} pre 0 {} hit 0 0, refer/active: {}/{}",
            row.uid, row.pid, row.ranges, row.anon_pages, row.file_pages, row.advised,
            1 + u8::from(row.active), u8::from(row.active)
        );
    }
    Ok(())
}

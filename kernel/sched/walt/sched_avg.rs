// SPDX-License-Identifier: GPL-2.0-only

//! Window averages and idle-state bias for WALT runqueues.
#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering::Relaxed, //
};
use kernel::error::code::EAGAIN;

use crate::ffi::avg::{
    self,
    Cluster,
    Cpu,
    Hysteresis,
    LockedSamples,
    Stats,
    CONSERVATIVE_BOOST,
    LARGE_CPU_THROTTLED_CAP_THRESH,
    LEGACY_REASONS,
    TRAILBLAZER_BOOST_THRESH_IPC, //
};

const NSEC_PER_MSEC: u64 = 1_000_000;
const NR_THRESHOLD_PCT: u64 = 40;
const BUSY_NR_RUN: u64 = 3;
const BUSY_LOAD_FACTOR: u64 = 10;
static LAST_GET_TIME: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(crate) fn div(dividend: u64, divisor: u64) -> u64 {
    if divisor == 0 {
        0
    } else {
        dividend / divisor
    }
}

#[inline(always)]
fn elapsed(cpu: Cpu, now: u64, samples: &LockedSamples) -> u64 {
    let diff = now.wrapping_sub(samples.last_time);
    if (diff as i64) < 0 {
        avg::clock_backwards(cpu, now, samples.last_time, samples.last_cpu);
    }
    diff
}

fn scaled(product: u64, count: u64, diff: u64, period: u64) -> u64 {
    let product = product.wrapping_add(count.wrapping_mul(diff));
    div(product.wrapping_mul(100), period)
}

fn rounded(scaled: u64) -> i32 {
    (scaled.wrapping_add(NR_THRESHOLD_PCT) / 100) as i32
}

pub(crate) fn poll() -> bool {
    let mut now = avg::clock();
    let period = now.wrapping_sub(LAST_GET_TIME.load(Relaxed));
    if avg::disabled() {
        return false;
    }
    if period == 0 {
        return true;
    }

    let large_capacity_low = avg::largest_capacity() < u64::from(LARGE_CPU_THROTTLED_CAP_THRESH);
    let mut trailblazer = false;
    for cpu in avg::possible() {
        trailblazer |= cpu.trailblazer()
            && avg::largest_mask().contains(cpu.id())
            && cpu.ipc() >= u64::from(TRAILBLAZER_BOOST_THRESH_IPC)
            && !large_capacity_low;

        let mut samples = cpu.lock_samples();
        now = avg::clock();
        let diff = elapsed(cpu, now, &samples);
        let nr = scaled(samples.nr_product, samples.nr, diff, period);
        let misfit = scaled(samples.big_product, cpu.big(), diff, period);
        let giant = scaled(samples.giant_product, cpu.giant(), diff, period);
        let stats = Stats {
            nr: rounded(nr),
            nr_misfit: rounded(misfit),
            nr_max: samples.nr_max as i32,
            nr_scaled: nr as i32,
            nr_giant: rounded(giant),
        };
        cpu.store_stats(stats);
        avg::trace_avg(cpu, stats, trailblazer);

        samples.last_time = now;
        samples.last_cpu = samples.local_cpu();
        samples.nr_product = 0;
        samples.big_product = 0;
        samples.giant_product = 0;
        samples.nr_max = samples.nr;
    }

    if trailblazer {
        avg::set_trailblazer(now);
    }
    for cluster in avg::clusters() {
        let count = u64::from(cluster.cpu_count());
        let mut sum = 0u32;
        for cpu in cluster.cpus() {
            let pct = div(cpu.window_util().wrapping_mul(100), cpu.arch_capacity());
            sum = sum.wrapping_add(pct as u32);
        }
        cluster.set_util_pct(div(u64::from(sum), count) as u32);
    }

    if avg::possible().any(|cpu| cpu.hyst().coloc.load(Relaxed) != 0)
        && avg::rtgb_active_time() >= avg::coloc_max_ms() * NSEC_PER_MSEC
    {
        update_hyst_times();
    }
    LAST_GET_TIME.store(now, Relaxed);
    true
}

pub(crate) fn update_hyst_times() {
    let rtgb_active = avg::rtgb_active()
        && avg::boost_type() != CONSERVATIVE_BOOST
        && avg::rtgb_active_time() < avg::coloc_max_ms() * NSEC_PER_MSEC;
    for cpu in avg::possible() {
        let hyst = cpu.hyst();
        let capacity = cpu.arch_capacity();
        let pct = avg::coloc_busy_pct(cpu);
        hyst.busy.store(avg::busy_for(cpu), Relaxed);
        hyst.coloc.store(avg::coloc_for(cpu, rtgb_active), Relaxed);
        let coloc_busy = (capacity / 100)
            .wrapping_mul(pct)
            .wrapping_add((capacity % 100).wrapping_mul(pct) / 100);
        hyst.coloc_busy.store(coloc_busy, Relaxed);
        hyst.util.store(avg::util_for(cpu), Relaxed);
    }
}

#[inline(always)]
fn update_busy_end(cpu: Cpu, enq: i32, prev_nr: u64, nr: u64, now: u64, hyst: &Hysteresis) {
    if cpu.is_max_cluster()
        && avg::obet()
        && (avg::largest_mask().weight() > 1 || !avg::pipeline_in_progress())
    {
        return;
    }
    if hyst.busy.load(Relaxed) == 0
        && hyst.coloc.load(Relaxed) == 0
        && hyst.util.load(Relaxed) == 0
        && hyst.legacy.load(Relaxed) == 0
    {
        return;
    }

    let nr_trigger = prev_nr >= BUSY_NR_RUN && nr < BUSY_NR_RUN;
    let mut load = false;
    let mut coloc = false;
    let mut util = false;
    if enq < 0 {
        load = cpu.util().wrapping_mul(BUSY_LOAD_FACTOR) > cpu.capacity();
        coloc = cpu.util() > hyst.coloc_busy.load(Relaxed);
        let mut total = 0u64;
        for possible in avg::possible() {
            total = total.wrapping_add(possible.util());
            if total >= avg::util_threshold(cpu) {
                util = true;
                break;
            }
        }
    }

    let busy_trigger = nr_trigger
        || load
        || (cfg!(CONFIG_SCHED_CONSERVATIVE_BOOST_LPM_BIAS)
            && avg::boost_type() == CONSERVATIVE_BOOST);
    let busy = if busy_trigger {
        hyst.busy.load(Relaxed)
    } else {
        0
    };
    let coloc = if nr_trigger || coloc {
        hyst.coloc.load(Relaxed)
    } else {
        0
    };
    let util = if util { hyst.util.load(Relaxed) } else { 0 };
    let time = busy.max(coloc).max(util).max(hyst.legacy.load(Relaxed));
    if time != 0 {
        hyst.end.store(now.wrapping_add(time), Relaxed);
        avg::trace_hyst(cpu, time, prev_nr, || {
            (
                hyst.busy.load(Relaxed),
                hyst.coloc.load(Relaxed),
                hyst.util.load(Relaxed),
                hyst.legacy.load(Relaxed),
            )
        });
    }
}

#[inline(always)]
pub(crate) fn update_nr_prod(cpu: Cpu, enq: i32) {
    let mut samples = cpu.lock_samples();
    let prev_nr = samples.nr;
    let now = avg::clock();
    let diff = elapsed(cpu, now, &samples);
    samples.last_time = now;
    samples.last_cpu = samples.local_cpu();
    let nr = u64::from(cpu.running().wrapping_add(enq as u32));
    samples.nr = nr;
    samples.nr_max = samples.nr_max.max(nr);

    if enq != 0 {
        update_busy_end(cpu, enq, prev_nr, nr, now, cpu.hyst());
    }

    samples.nr_product = samples.nr_product.wrapping_add(prev_nr.wrapping_mul(diff));
    samples.big_product = samples
        .big_product
        .wrapping_add(cpu.big().wrapping_mul(diff));
    samples.giant_product = samples
        .giant_product
        .wrapping_add(cpu.giant().wrapping_mul(diff));
}

pub(crate) fn cpu_util_pct(cpu: Cpu) -> u32 {
    let (util, capacity) = cpu.prev_window();
    div(util.min(capacity).wrapping_mul(100), capacity) as u32
}

pub(crate) fn lpm_disallowed_time(cpu: Cpu) -> (i32, Option<u64>) {
    let now = avg::clock();
    let end = cpu.hyst().end.load(Relaxed);
    if avg::disabled() || avg::quiet() {
        (EAGAIN.to_errno(), None)
    } else if cpu.reserved() {
        (0, Some(10 * NSEC_PER_MSEC))
    } else if now < end {
        (0, Some(end - now))
    } else {
        (i32::MAX, None)
    }
}

pub(crate) fn update_legacy_hyst(cluster: Cluster) {
    for cpu in cluster.cpus() {
        let mut max_ms = 0;
        for reason in 0..LEGACY_REASONS {
            if cluster.active_reasons() & (1 << reason) != 0 {
                max_ms = max_ms.max(cpu.legacy_ms(reason));
            }
        }
        cpu.hyst()
            .legacy
            .store(u64::from(max_ms) * NSEC_PER_MSEC, Relaxed);
    }
}

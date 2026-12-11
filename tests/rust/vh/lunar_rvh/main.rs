// SPDX-License-Identifier: GPL-2.0

//! Rust half of the lunar_rvh sample: attaches to the restricted hook
//! `android_rvh_cpuinfo_c_show` (every read of `/proc/cpuinfo`; 6.18 has no restricted meminfo
//! hook) in the final phase of `lunar::module!` and prints
//! `lunar_rvh: restricted hook hit <n>` from it. A restricted hook cannot be detached, so the
//! module holds a reference on itself and `rmmod lunar_rvh` fails.
//!
//! On 6.12 it also attaches to `android_rvh_tick_entry`, which takes the runqueue as
//! `&RqLocked` (the tick holds its lock), counts the ticks and the ticks whose runqueue is not
//! this CPU's, and prints both from the cpuinfo hook: `lunar_rvh: tick_entry ticks=<n>
//! other_cpu=0`. The tick prints nothing itself: printk under the runqueue lock can deadlock.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::vendor_hook::RestrictedModule;

lunar::branch! {
    android16_6_12 => {
        lunar::module! {
            type: Rvh,
            name: "lunar_rvh",
            description: "Sample: a restricted Android vendor hook in Rust",
            restricted_hooks: [cpuinfo_c_show => &HITS, tick_entry => &TICKS],
            restricted_failure: disable,
        }

        /// Calls of the tick hook, and those whose runqueue was not this CPU's.
        struct Ticks {
            calls: AtomicU64,
            other_cpu: AtomicU64,
        }

        static TICKS: Ticks = Ticks {
            calls: AtomicU64::new(0),
            other_cpu: AtomicU64::new(0),
        };

        /// `android_rvh_tick_entry(struct rq *rq)`, from `sched_tick()` with `rq->__lock` held.
        #[lunar::hook(android_rvh_tick_entry)]
        fn tick_entry(data: &Ticks, rq: &lunar::sched::RqLocked) {
            if !ENABLED.load(Ordering::Acquire) {
                return;
            }
            // C: preempt_disable(); if (cpu_of(rq) != smp_processor_id()) ...
            let pin = lunar::sync::PreemptGuard::new();
            if rq.cpu() != lunar::cpu::this(&pin).id() {
                data.other_cpu.fetch_add(1, Ordering::Relaxed);
            }
            data.calls.fetch_add(1, Ordering::Relaxed);
        }

        fn report_ticks() {
            let calls = TICKS.calls.load(Ordering::Relaxed);
            let other = TICKS.other_cpu.load(Ordering::Relaxed);
            pr_info!("tick_entry ticks={} other_cpu={}\n", calls, other);
        }
    }
    android17_6_18 => {
        lunar::module! {
            type: Rvh,
            name: "lunar_rvh",
            description: "Sample: a restricted Android vendor hook in Rust",
            restricted_hooks: [cpuinfo_c_show => &HITS],
            restricted_failure: disable,
        }

        fn report_ticks() {}
    }
}

struct Hits(AtomicU64);

struct Rvh;

impl lunar::Module for Rvh {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("restricted hook registered\n");
        Ok(Rvh)
    }
}

impl RestrictedModule for Rvh {
    fn disable(&mut self) {
        ENABLED.store(false, Ordering::Release);
    }
}

static HITS: Hits = Hits(AtomicU64::new(0));
static ENABLED: AtomicBool = AtomicBool::new(true);

/// `android_rvh_cpuinfo_c_show(struct seq_file *m)`.
#[lunar::hook(android_rvh_cpuinfo_c_show)]
fn cpuinfo_c_show(data: &Hits, _m: &lunar::hooks::SeqFile) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let n = data.0.fetch_add(1, Ordering::Relaxed) + 1;
    pr_info!("restricted hook hit {}\n", n);
    report_ticks();
}

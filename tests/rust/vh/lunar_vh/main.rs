// SPDX-License-Identifier: GPL-2.0

//! Rust half of the lunar_vh sample: counts `android_vh_meminfo_proc_show` calls (every read of
//! `/proc/meminfo`) through `lunar::vendor_hook`, printing `lunar_vh: meminfo hook hit <n>` from
//! the hook. Unloading detaches the hook, so later reads print nothing. It also counts context
//! switches through the plain `sched_switch` tracepoint and CPUFreq limit changes through
//! `cpu_frequency_limits`, and prints both counts when it unloads.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::task::Task;
use lunar::vendor_hook::Registration;

lunar::module! {
    type: Vh,
    name: "lunar_vh",
    description: "Sample: a normal Android vendor hook in Rust",
}

struct Hits(AtomicU64);

static SWITCHES: Hits = Hits(AtomicU64::new(0));
static LIMITS: Hits = Hits(AtomicU64::new(0));

/// `android_vh_meminfo_proc_show(struct seq_file *m)`.
#[lunar::hook(android_vh_meminfo_proc_show)]
fn meminfo_proc_show(data: &Hits, _m: &lunar::hooks::SeqFile) {
    let n = data.0.fetch_add(1, Ordering::Relaxed) + 1;
    pr_info!("meminfo hook hit {}\n", n);
}

/// `trace_sched_switch(bool preempt, struct task_struct *prev, struct task_struct *next,
/// unsigned int prev_state)`, from `__schedule()` with IRQs off and the runqueue lock held.
#[lunar::hook(sched_switch)]
fn sched_switch(data: &Hits, _preempt: bool, _prev: &Task, _next: &Task, _state: u32) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

/// `trace_cpu_frequency_limits(struct cpufreq_policy *policy)`, from `cpufreq_set_policy()`.
#[lunar::hook(cpu_frequency_limits)]
fn cpu_frequency_limits(data: &Hits, policy: &lunar::cpufreq::Policy<'_>) {
    let n = data.0.fetch_add(1, Ordering::Relaxed) + 1;
    pr_info!("cpu{} limits changed ({})\n", policy.cpu(), n);
}

struct Vh {
    _hook: Registration<meminfo_proc_show::Hook>,
    switch: Option<Registration<sched_switch::Hook>>,
    limits: Option<Registration<cpu_frequency_limits::Hook>>,
}

impl lunar::Module for Vh {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let hook = meminfo_proc_show::register_owned(Hits(AtomicU64::new(0)))?;
        let switch = sched_switch::register(&SWITCHES)?;
        let limits = cpu_frequency_limits::register(&LIMITS)?;
        pr_info!("hook registered\n");
        Ok(Vh {
            _hook: hook,
            switch: Some(switch),
            limits: Some(limits),
        })
    }
}

impl Drop for Vh {
    fn drop(&mut self) {
        // Detach first: the count is final once no CPU can still be in the probe.
        drop(self.switch.take());
        drop(self.limits.take());
        let switches = SWITCHES.0.load(Ordering::Relaxed);
        let limits = LIMITS.0.load(Ordering::Relaxed);
        pr_info!(
            "unloading after {} context switches, {} limit changes\n",
            switches,
            limits
        );
    }
}

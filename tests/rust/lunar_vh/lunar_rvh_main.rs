// SPDX-License-Identifier: GPL-2.0

//! Rust half of the lunar_rvh sample: attaches to the restricted hook
//! `android_rvh_cpuinfo_c_show` (every read of `/proc/cpuinfo`; 6.18 has no restricted meminfo
//! hook) in the final phase of `lunar::module!` and prints
//! `lunar_rvh: restricted hook hit <n>` from it. A restricted hook cannot be detached, so the
//! module holds a reference on itself and `rmmod lunar_rvh` fails.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::vendor_hook::RestrictedModule;

lunar::module! {
    type: LunarRvh,
    name: "lunar_rvh",
    authors: ["LunarKernel Developers"],
    description: "Sample: a restricted Android vendor hook in Rust",
    license: "GPL",
    restricted_hooks: [CpuinfoShow => &HITS],
    restricted_failure: disable,
}

struct Hits(AtomicU64);

static HITS: Hits = Hits(AtomicU64::new(0));
static ENABLED: AtomicBool = AtomicBool::new(true);

lunar::restricted_vendor_hook! {
    /// `android_rvh_cpuinfo_c_show(struct seq_file *m)`.
    struct CpuinfoShow: android_rvh_cpuinfo_c_show(data: &Hits, _m) => on_cpuinfo_show;
}

fn on_cpuinfo_show(data: &Hits, _m: &lunar::hooks::SeqFile) {
    if !ENABLED.load(Ordering::Acquire) {
        return;
    }
    let n = data.0.fetch_add(1, Ordering::Relaxed) + 1;
    pr_info!("restricted hook hit {}\n", n);
}

struct LunarRvh;

impl kernel::Module for LunarRvh {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("restricted hook registered\n");
        Ok(LunarRvh)
    }
}

impl RestrictedModule for LunarRvh {
    fn disable(&mut self) {
        ENABLED.store(false, Ordering::Release);
    }
}

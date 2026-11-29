// SPDX-License-Identifier: GPL-2.0

//! Rust half of the lunar_vh sample: counts `android_vh_meminfo_proc_show` calls (every read of
//! `/proc/meminfo`) through `lunar::vendor_hook`, printing `lunar_vh: meminfo hook hit <n>` from
//! the hook. Unloading detaches the hook, so later reads print nothing.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::vendor_hook::Registration;

lunar::module! {
    type: LunarVh,
    name: "lunar_vh",
    authors: ["LunarKernel Developers"],
    description: "Sample: a normal Android vendor hook in Rust",
    license: "GPL",
}

struct Hits(AtomicU64);

lunar::vendor_hook! {
    /// `android_vh_meminfo_proc_show(struct seq_file *m)`.
    struct MeminfoShow: android_vh_meminfo_proc_show(data: &Hits, _m) => on_meminfo_show;
}

fn on_meminfo_show(data: &Hits, _m: &lunar::hooks::SeqFile) {
    let n = data.0.fetch_add(1, Ordering::Relaxed) + 1;
    pr_info!("meminfo hook hit {}\n", n);
}

struct LunarVh {
    _hook: Registration<MeminfoShow>,
}

impl kernel::Module for LunarVh {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let hook = Registration::<MeminfoShow>::new(Hits(AtomicU64::new(0)), GFP_KERNEL)?;
        pr_info!("hook registered\n");
        Ok(LunarVh { _hook: hook })
    }
}

impl Drop for LunarVh {
    fn drop(&mut self) {
        pr_info!("unloading\n");
    }
}

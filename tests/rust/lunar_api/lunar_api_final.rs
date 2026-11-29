// SPDX-License-Identifier: GPL-2.0

//! The `module!` form with restricted hooks and `modinfo`, with the default author and license.
//!
//! The module declares the restricted hook `android_rvh_sched_fork`, but its
//! `RestrictedModule::active` returns false: nothing registers, nothing pins the module, and
//! `rmmod lunar_api_final` works, which the QEMU section in tests/compare/rust/lunar_api checks
//! before it loads the module again. `modinfo` shows `softdep=pre: lunar_api`.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::task::Task;
use lunar::vendor_hook::RestrictedModule;

lunar::module! {
    type: LunarApiFinal,
    name: "lunar_api_final",
    description: "Lunar interface check: restricted hooks that a module leaves unregistered",
    restricted_hooks: [Fork => &FORKS],
    restricted_failure: disable,
    modinfo: [softdep = "pre: lunar_api"],
}

struct Forks(AtomicU64);

static FORKS: Forks = Forks(AtomicU64::new(0));

lunar::restricted_vendor_hook! {
    /// `android_rvh_sched_fork(struct task_struct *p)`.
    struct Fork: android_rvh_sched_fork(data: &Forks, task) => on_fork;
}

fn on_fork(data: &Forks, task: &Task) {
    if !task.is_current() {
        data.0.fetch_add(1, Ordering::Relaxed);
    }
}

struct LunarApiFinal;

impl Module for LunarApiFinal {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("ok\n");
        Ok(LunarApiFinal)
    }
}

impl RestrictedModule for LunarApiFinal {
    fn active(&self) -> bool {
        false
    }

    fn disable(&mut self) {}
}

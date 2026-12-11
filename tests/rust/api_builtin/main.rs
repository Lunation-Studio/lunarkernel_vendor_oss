// SPDX-License-Identifier: GPL-2.0

//! A module declared with `permanent: true`, built into the kernel.
//!
//! Built in, the skeleton of `lunar::module!` takes its other arm: `THIS_MODULE` is NULL, the
//! `.modinfo` lines carry the `lunar_api_builtin.` prefix and a `file=` line, and the init runs
//! from an `.initcall6.init` entry instead of `init_module`. At boot the module attaches a
//! permanent vendor hook, checks that other data gets `EBUSY`, calls `module::pin` (nothing to
//! pin when built in) and prints `lunar_api_builtin: ok`. `modules.builtin.modinfo` shows
//! `lunar_api_builtin.built_with=DDK`.

#![forbid(unsafe_code)]

use core::sync::atomic::AtomicU64;
use lunar::module::{
    Forever,
    PermanentModule, //
};
use lunar::prelude::*;
use lunar::vendor_hook::Permanent;

use ffi::rwsem_read_wait_start;

mod ffi;

lunar::module! {
    type: ApiBuiltin,
    name: "lunar_api_builtin",
    description: "Lunar interface check: a built-in module that can never be unloaded",
    permanent: true,
    modinfo: [built_with = "DDK"],
}

struct Hits(AtomicU64);

static WAITS: Hits = Hits(AtomicU64::new(0));
static OTHER: Hits = Hits(AtomicU64::new(0));

struct ApiBuiltin {
    _wait: Permanent<rwsem_read_wait_start::Hook>,
}

impl PermanentModule for ApiBuiltin {
    fn init(module: &'static ThisModule, forever: Forever) -> Result<Self> {
        let wait = rwsem_read_wait_start::register_permanent(&WAITS, forever)?;
        if rwsem_read_wait_start::register_permanent(&OTHER, forever).err() != Some(EBUSY) {
            return Err(EINVAL);
        }
        lunar::module::pin(module);
        pr_info!("ok\n");
        Ok(Self { _wait: wait })
    }
}

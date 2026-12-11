// SPDX-License-Identifier: GPL-2.0-only

//! Xiaomi exit-time niceness policy.

#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

lunar::module! {
    type: ProcExit,
    name: "proc_exit",
    description: "Xiaomi process exit priority adjustment",
}

fn exit_nice(exiting: bool, old_nice: i32, comm: &[u8]) -> i32 {
    if !exiting || old_nice <= 0 {
        old_nice
    } else if comm.starts_with(b".android.camera") {
        -20
    } else {
        0
    }
}

struct ProcExit {
    _hook: ffi::Hook,
}

impl Module for ProcExit {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let hook = ffi::Hook::register()?;
        pr_info!("proc_exit: module init!");
        Ok(Self { _hook: hook })
    }
}

impl Drop for ProcExit {
    fn drop(&mut self) {
        pr_info!("proc_exit: module exit!");
    }
}

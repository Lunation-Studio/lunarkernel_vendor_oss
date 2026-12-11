// SPDX-License-Identifier: GPL-2.0
//! Four fatal signals, F(task), global consecutive-TGID suppression.
#![deny(unsafe_code)]

use lunar::prelude::*;

use lunar::vendor_hook::Registration;

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MilletSig,
    name: "millet_sig",
    description: "Xiaomi millet frozen-task signal notifications, in Rust",
}

struct MilletSig {
    _hook: Registration<ffi::do_send_sig_info::Hook>,
    _slot: common::ffi::SlotRegistration,
}

impl lunar::Module for MilletSig {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter sig_mod_init func!\n");
        let slot = ffi::register()?;
        let hook = ffi::register_hook()?;
        Ok(Self {
            _hook: hook,
            _slot: slot,
        })
    }
}

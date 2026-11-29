// SPDX-License-Identifier: GPL-2.0
//! Four fatal signals, F(task), global consecutive-TGID suppression.
#![deny(unsafe_code)]

#[path = "ffi/signal.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: MilletSig,
    name: "millet_sig",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet frozen-task signal notifications, in Rust",
    license: "GPL",
}

use lunar::vendor_hook::Registration;

struct MilletSig {
    _hook: Registration<boundary::Signal>,
    _slot: ffi::SlotRegistration,
}

impl kernel::Module for MilletSig {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter sig_mod_init func!\n");
        let slot = boundary::register()?;
        let hook = boundary::register_hook()?;
        Ok(Self {
            _hook: hook,
            _slot: slot,
        })
    }
}

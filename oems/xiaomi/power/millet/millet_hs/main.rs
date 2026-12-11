// SPDX-License-Identifier: GPL-2.0
//! Type 6 downlink -> type 6 uplink through monitor 1, exactly as stock.
#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MilletHs,
    name: "millet_hs",
    description: "Xiaomi millet handshake relay, in Rust",
}

struct MilletHs {
    _slot: common::ffi::SlotRegistration,
}

impl lunar::Module for MilletHs {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter millet_hs_init func!\n");
        Ok(Self {
            _slot: ffi::register()?,
        })
    }
}

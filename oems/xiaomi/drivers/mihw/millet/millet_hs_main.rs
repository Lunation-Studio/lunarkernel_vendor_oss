// SPDX-License-Identifier: GPL-2.0
//! Type 6 downlink -> type 6 uplink through monitor 1, exactly as stock.
#![deny(unsafe_code)]

#[path = "ffi/handshake.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: MilletHs,
    name: "millet_hs",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet handshake relay, in Rust",
    license: "GPL",
}

struct MilletHs {
    _slot: ffi::SlotRegistration,
}

impl kernel::Module for MilletHs {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter millet_hs_init func!\n");
        Ok(Self {
            _slot: boundary::register()?,
        })
    }
}

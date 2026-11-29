// SPDX-License-Identifier: GPL-2.0
//! OEM Binder events, stock UID partitions, source filtering and type 3 queries.
#![deny(unsafe_code)]

#[path = "ffi/binder_events.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: MilletBinder,
    name: "millet_binder",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet Binder and Binder status events, in Rust",
    license: "GPL",
}

struct MilletBinder {
    _callbacks: boundary::Installed,
}

impl kernel::Module for MilletBinder {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter init_millet_binder_drv func!\n");
        Ok(Self {
            _callbacks: boundary::Installed::new()?,
        })
    }
}

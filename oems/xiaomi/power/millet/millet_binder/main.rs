// SPDX-License-Identifier: GPL-2.0
//! OEM Binder events, stock UID partitions, source filtering and type 3 queries.
#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MilletBinder,
    name: "millet_binder",
    description: "Xiaomi millet Binder and Binder status events, in Rust",
}

struct MilletBinder {
    _callbacks: ffi::Installed,
}

impl lunar::Module for MilletBinder {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter init_millet_binder_drv func!\n");
        Ok(Self {
            _callbacks: ffi::Installed::new()?,
        })
    }
}

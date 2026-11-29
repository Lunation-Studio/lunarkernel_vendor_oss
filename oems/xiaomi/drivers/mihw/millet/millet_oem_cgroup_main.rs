// SPDX-License-Identifier: GPL-2.0
//! Stock's private, disconnected cgroup policy table; do not connect it.
#![deny(unsafe_code)]

#[path = "ffi/cgroup.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: MilletOemCgroup,
    name: "millet_oem_cgroup",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet private OEM cgroup policy table, in Rust",
    license: "GPL",
}

struct MilletOemCgroup;

impl kernel::Module for MilletOemCgroup {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter oem_cgrp_init func!\n");
        boundary::prepare();
        Ok(Self)
    }
}

// SPDX-License-Identifier: GPL-2.0
//! Stock's private, disconnected cgroup policy table; do not connect it.
#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

lunar::module! {
    type: MilletOemCgroup,
    name: "millet_oem_cgroup",
    description: "Xiaomi millet private OEM cgroup policy table, in Rust",
}

struct MilletOemCgroup;

impl lunar::Module for MilletOemCgroup {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_err!("enter oem_cgrp_init func!\n");
        ffi::prepare();
        Ok(Self)
    }
}

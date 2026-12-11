// SPDX-License-Identifier: GPL-2.0

//! Imports both a function and a C-defined variable from lunar_shim.

use lunar::prelude::*;

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: ShimUser,
    name: "lunar_shim_user",
    description: "Shared shim C export consumer",
}

struct ShimUser;

impl lunar::Module for ShimUser {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let (sum, applied, value) = ffi::exercise();
        if (sum, applied, value) != (42, 42, 41) {
            return Err(EINVAL);
        }
        pr_info!(
            "SHIM user sum={} callback={} value={}\n",
            sum,
            applied,
            value
        );
        Ok(Self)
    }
}

impl Drop for ShimUser {
    fn drop(&mut self) {
        pr_info!("SHIM user removed\n");
    }
}

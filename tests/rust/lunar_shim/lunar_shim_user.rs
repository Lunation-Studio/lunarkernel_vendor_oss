// SPDX-License-Identifier: GPL-2.0

//! Imports both a function and a C-defined variable from lunar_shim.

use lunar::prelude::*;

lunar::module! {
    type: LunarShimUser,
    name: "lunar_shim_user",
    authors: ["LunarKernel Developers"],
    description: "Shared shim C export consumer",
    license: "GPL",
}

extern "C" {
    fn lunar_shim_add(a: i32, b: i32) -> i32;
    fn lunar_shim_apply(callback: Option<unsafe extern "C" fn(i32) -> i32>, value: i32) -> i32;
    fn lunar_shim_read_int(value: *const i32) -> i32;
    static lunar_shim_value: i32;
}

extern "C" fn twice(value: i32) -> i32 {
    value * 2
}

struct LunarShimUser;

impl kernel::Module for LunarShimUser {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        // SAFETY: module symbol dependencies keep lunar_shim loaded. The callback has the exact
        // C integer prototype; the variable is read using the sample's READ_ONCE export.
        let (sum, applied, value) = unsafe {
            (
                lunar_shim_add(20, 22),
                lunar_shim_apply(Some(twice), 21),
                lunar_shim_read_int(core::ptr::addr_of!(lunar_shim_value)),
            )
        };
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

impl Drop for LunarShimUser {
    fn drop(&mut self) {
        pr_info!("SHIM user removed\n");
    }
}

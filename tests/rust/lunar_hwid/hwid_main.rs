// SPDX-License-Identifier: GPL-2.0-only

//! Provides a hardware ID for the r66 driver test profile.

#![forbid(unsafe_code)]

use lunar::prelude::*;

lunar::module! {
    type: Hwid,
    name: "hwid",
    authors: ["LunarKernel Developers"],
    description: "Driver test hardware ID",
    license: "GPL v2",
}

lunar::declare_param! { static HWID_VALUE: uint = 0, name: hwid_value, perm: 0o444; }

lunar::export! {
    fn get_hw_country_version() -> u32 {
        HWID_VALUE.get() >> 20
    }
}

struct Hwid;

impl Module for Hwid {
    fn init(_: &'static ThisModule) -> Result<Self> {
        Ok(Self)
    }
}

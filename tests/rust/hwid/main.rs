// SPDX-License-Identifier: GPL-2.0-only

//! Provides a hardware ID for the r66 driver test profile.

#![forbid(unsafe_code)]

use lunar::prelude::*;

lunar::module! {
    type: Hwid,
    name: "hwid",
    description: "Driver test hardware ID",
    license: "GPL v2",
}

lunar::params! {
    HWID_VALUE: u32 {
        perm: read_only,
        description: "Hardware ID that get_hw_country_version returns shifted right by 20",
    },
}

#[lunar::export(c_header)]
fn get_hw_country_version() -> u32 {
    HWID_VALUE.get() >> 20
}

struct Hwid;

impl Module for Hwid {
    fn init(_: &'static ThisModule) -> Result<Self> {
        Ok(Self)
    }
}

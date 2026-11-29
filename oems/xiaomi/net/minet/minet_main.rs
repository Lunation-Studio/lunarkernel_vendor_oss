// SPDX-License-Identifier: GPL-2.0-only

//! The Xiaomi network flow and idle reporting module.

#![deny(unsafe_code)]

mod ffi;
mod limiter;
mod tracker;

use lunar::prelude::*;

lunar::module! {
    type: Minet,
    name: "minet",
    authors: ["LunarKernel Developers"],
    description: "driver for minet",
    license: "GPL v2",
    alias: ["rtnl-link-minet"],
}

lunar::declare_param! {
    static MINET_UID: int = 1, name: minet_uid, perm: 0o400,
    description: "app uid for minet to monitor";
}

struct Minet {
    _control: ffi::Control,
}

impl Module for Minet {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _control: ffi::Control::start(module)?,
        })
    }
}

fn track_input(uid: u32, name: &[u8; 16]) {
    limiter::packet(uid, name);
}

// SPDX-License-Identifier: GPL-2.0-only

//! The Xiaomi network flow and idle reporting module.

#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;
mod limiter;
mod tracker;

lunar::module! {
    type: Minet,
    name: "minet",
    description: "driver for minet",
    license: "GPL v2",
    alias: ["rtnl-link-minet"],
}

lunar::params! {
    MINET_UID: i32 {
        default: 1,
        perm: root_read,
        description: "app uid for minet to monitor",
    },
}

fn track_input(uid: u32, name: &[u8; 16]) {
    limiter::packet(uid, name);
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

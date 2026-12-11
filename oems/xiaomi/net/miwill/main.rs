// SPDX-License-Identifier: GPL-2.0-only

//! MiWiLL link and embedded application flow monitor.

#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

mod control;
mod link;
mod mode;
mod protocol;
mod tracker;

lunar::module! {
    type: Miwill,
    name: "miwill",
    description: "driver for MiWiLL-capable device",
    license: "GPL v2",
    alias: ["rtnl-link-miwill"],
}

struct Miwill {
    _driver: ffi::Driver,
}

impl Module for Miwill {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _driver: ffi::Driver::start()?,
        })
    }
}

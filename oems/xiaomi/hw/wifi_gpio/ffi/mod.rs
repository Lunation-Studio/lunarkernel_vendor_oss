// SPDX-License-Identifier: GPL-2.0-only

//! Generic-netlink transport and the stock module-mode hardware-ID import.

#![allow(unsafe_code)]

use lunar::{
    genl::{
        self,
        Allocation,
        Attr,
        Command,
        Config,
        MulticastGroup,
        Policy, //
    },
    prelude::*, //
};

lunar::import! {
    stock: "hwid",
    #[cfg(MODULE)]
    fn get_hw_country_version() -> u32;
}

pub(crate) struct Family(
    #[expect(
        dead_code,
        reason = "held only so that the family stays registered until the driver drops it"
    )]
    genl::Registration,
);

impl Family {
    pub(crate) fn new(module: &ThisModule) -> Result<Self> {
        // SAFETY: The driver owns the family and drains platform callbacks before dropping it.
        Ok(Self(unsafe { SAR.register(module) }?))
    }
}

static SAR: genl::Family = genl::Family::new(Config {
    name: c"wifi_sar",
    version: 1,
    policy: &[Policy::unspecified(0), Policy::U32],
    reserved_start: 3,
    all_namespaces: false,
    commands: &[Command::legacy_admin(1, |_| {
        lunar::error::to_result(crate::sample())
    })],
    groups: &[MulticastGroup::const_new(c"sar_event")],
});

#[cfg(MODULE)]
pub(crate) fn country() -> u32 {
    // SAFETY: the module loader pins the provider of this native, argument-free symbol.
    unsafe { get_hw_country_version() }
}

pub(crate) fn multicast(level: u32) -> i32 {
    match SAR.multicast(
        2,
        0,
        &[Attr {
            id: 1,
            data: &level.to_ne_bytes(),
        }],
        Allocation::Sleepable,
    ) {
        Ok(()) | Err(ESRCH) => 0,
        Err(error) => error.to_errno(),
    }
}

// SPDX-License-Identifier: GPL-2.0-only

//! Generic netlink control and device notifications.

use lunar::{
    genl::{
        self,
        Allocation,
        Attr,
        Command,
        Config,
        MulticastGroup,
        Policy,
        Request, //
    },
    netdev::Rtnl,
    prelude::*,
    sync::StaticMutex, //
};

use crate::tracker;

static FAMILY: genl::Family = genl::Family::new(Config {
    name: c_str!("miwill_genl"),
    version: 1,
    policy: &[
        Policy::unspecified(0),
        Policy::string(0),
        Policy::U8,
        Policy::string(0),
        Policy::binary(0),
        Policy::string(0),
        Policy::string(0),
        Policy::U32,
        Policy::U8,
        Policy::unspecified(0),
    ],
    reserved_start: 6,
    all_namespaces: false,
    commands: &[
        Command::legacy_admin(1, set),
        Command::legacy_admin(2, |_| Ok(())),
        Command::legacy_admin(4, set_flows),
    ],
    groups: &[MulticastGroup::const_new(c_str!("miwill_event"))],
});

static REGISTRATION: StaticMutex<Option<genl::Registration>> = StaticMutex::new(None);
static READY: StaticMutex<bool> = StaticMutex::new(false);

pub(super) fn init() -> Result {
    REGISTRATION.init(c_str!("miwill_family"))?;
    READY.init(c_str!("miwill_command"))
}

fn set(request: &Request<'_>) -> Result {
    let attrs = core::array::from_fn(|index| request.attr(index as u16 + 1));
    let ready = READY.lock()?;
    if !*ready {
        return Ok(());
    }
    let rtnl = Rtnl::lock();
    crate::set_options(attrs, |name| super::Device::lookup(&rtnl, name))
}

fn set_flows(request: &Request<'_>) -> Result {
    let ready = READY.lock()?;
    match request.attr(9).filter(|_| *ready) {
        Some(data) => tracker::set_apps(data),
        None => Ok(()),
    }
}

pub(super) fn notify(id: u16, data: &[u8]) {
    let _ = FAMILY.multicast(3, 0, &[Attr { id, data }], Allocation::Atomic);
}

pub(super) fn notify_ip(addr: u32) {
    notify(7, &addr.to_ne_bytes());
}

pub(super) fn notify_reset(reason: u8) {
    notify(8, &[reason]);
}

pub(super) struct Owner;

impl Owner {
    pub(super) fn start() -> Result<Self> {
        let mut owner = REGISTRATION.lock()?;
        // SAFETY: Device initialization calls once and shutdown drains all device producers.
        *owner = Some(unsafe { FAMILY.register(&crate::THIS_MODULE) }?);
        Ok(Self)
    }
}

pub(super) fn enable(enabled: bool) {
    if let Ok(mut ready) = READY.lock() {
        *ready = enabled;
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if let Ok(mut owner) = REGISTRATION.lock() {
            drop(owner.take());
        }
        tracker::clear();
    }
}

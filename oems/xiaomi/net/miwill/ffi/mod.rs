// SPDX-License-Identifier: GPL-2.0-only

//! MiWiLL netdevice registration and the kernel interfaces of the link.

#![allow(unsafe_code)]

mod control;
mod datapath;
mod device;
pub(crate) mod flow;
mod port;

use lunar::{
    bindings,
    netdev::LinkRegistration,
    notifier::netdev::Registration,
    prelude::*, //
};

pub(crate) use device::Device;

lunar::declare_param! {
    static MIWILL_COUNT: int = 1, name: miwill_cnt, perm: 0o400, description: "Number of miwill devices";
}

lunar::module_version!("miwill", "1.0");

pub(crate) struct Driver {
    _flow: flow::Owner,
    _links: LinkRegistration<device::Priv>,
    _notifier: Registration<device::Events>,
    _control: control::Owner,
}

impl Driver {
    pub(crate) fn start() -> Result<Self> {
        crate::mode::init()?;
        flow::init()?;
        control::init()?;
        let control = control::Owner::start()?;
        // SAFETY: The driver drops the observer after deleting its links and before module exit.
        let notifier = unsafe { Registration::new(device::Events) }?;
        let links = device::register()?;
        for _ in 0..MIWILL_COUNT.get() {
            links.create(c_str!("miw_oem%d"), 16, 16)?;
            // SAFETY: Module initialization is sleepable and holds no device locks here.
            unsafe { bindings::netdev_resched() };
        }
        let flow = flow::Owner::start()?;
        control::enable(true);
        Ok(Self {
            _flow: flow,
            _links: links,
            _notifier: notifier,
            _control: control,
        })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        control::enable(false);
    }
}

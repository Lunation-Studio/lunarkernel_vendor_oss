// SPDX-License-Identifier: GPL-2.0-only

//! Registration and teardown of the family and its optional hook.

#![allow(unsafe_code)]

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
    netfilter::{
        self,
        HookSpec,
        Packet,
        Point,
        Verdict, //
    },
    prelude::*,
    sync::StaticMutex, //
};

lunar::module_version! {
    miicmpfilter {
        version: c"1.0",
    },
}

struct HookState {
    stopping: bool,
    hook: Option<netfilter::Registration>,
}

pub(crate) struct Family {
    _registration: genl::Registration,
}

impl Family {
    pub(crate) fn register(module: &ThisModule) -> Result<Self> {
        HOOK.init(c"miicmpfilter_hook")?;
        // SAFETY: Family owns the registration and drops the hook before retiring the family.
        let registration = unsafe { FAMILY.register(module) }.map_err(|_| EPERM)?;
        Ok(Self {
            _registration: registration,
        })
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        if let Ok(mut state) = HOOK.lock() {
            state.stopping = true;
            drop(state.hook.take());
        }
    }
}

static FAMILY: genl::Family = genl::Family::new(Config {
    name: c"icmp_unreach",
    version: 1,
    policy: &[
        Policy::unspecified(0),
        Policy::U16,
        Policy::unspecified(16),
        Policy::unspecified(16),
    ],
    reserved_start: 4,
    all_namespaces: false,
    commands: &[
        Command::legacy_admin(1, open),
        Command::legacy_admin(2, close),
    ],
    groups: &[MulticastGroup::const_new(c"events")],
});

static HOOK: StaticMutex<HookState> = StaticMutex::new(HookState {
    stopping: false,
    hook: None,
});

fn open(_: &Request<'_>) -> Result {
    let mut state = HOOK.lock()?;
    if !state.stopping && state.hook.is_none() {
        // SAFETY: The family owner drains the hook before module exit, and inspect does not sleep.
        state.hook = unsafe {
            netfilter::Registration::batch(
                &crate::THIS_MODULE,
                [HookSpec {
                    family: netfilter::Family::Ipv4,
                    point: Point::PostRouting,
                    priority: i32::MIN,
                }],
                |packet, _| inspect(packet),
            )
        }
        .ok();
    }
    Ok(())
}

fn close(_: &Request<'_>) -> Result {
    drop(HOOK.lock()?.hook.take());
    Ok(())
}

fn inspect(packet: Packet<'_>) -> Verdict {
    if let Some(name) = packet.device_name() {
        let len = name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(name.len());
        crate::inspect(packet, &name[..len]);
    }
    Verdict::Accept
}

pub(crate) fn notify(port: u16, ip: &[u8], name: &[u8]) {
    let attrs = [
        Attr {
            id: 1,
            data: &port.to_ne_bytes(),
        },
        Attr { id: 2, data: ip },
        Attr { id: 3, data: name },
    ];
    let _ = FAMILY.multicast(3, 0, &attrs, Allocation::Atomic);
}

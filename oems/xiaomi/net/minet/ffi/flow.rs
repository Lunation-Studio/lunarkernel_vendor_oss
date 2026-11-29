// SPDX-License-Identifier: GPL-2.0-only

//! Netfilter registration and the conntrack UID slot used by the flow monitor.

use lunar::{
    netfilter::{
        self,
        ConntrackInfo,
        Family,
        HookSpec,
        Point,
        Registration,
        Verdict, //
    },
    prelude::*,
    workqueue::{
        DelayedWorkFn,
        WorkContext, //
    }, //
};

use crate::tracker;

pub(crate) fn with_apps<T>(call: impl FnOnce(&mut tracker::Apps) -> T) -> T {
    super::FLOW.with(|(apps, _)| call(apps))
}

pub(crate) struct Packet<'a> {
    skb: netfilter::Packet<'a>,
    pub(crate) len: u32,
    pub(crate) skb_len: u32,
    pub(crate) cpu: u32,
    pub(crate) gso: bool,
}

impl Packet<'_> {
    pub(crate) fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.skb.read(at)
    }

    pub(crate) fn uid(&self, input: bool) -> Option<u32> {
        let conn = self.skb.conntrack();
        let uid = self
            .skb
            .full_socket()
            .and_then(|socket| socket.owner_uid(true));
        let uid = uid
            .or_else(|| {
                let conn = conn.as_ref()?;
                if matches!(
                    conn.info(),
                    ConntrackInfo::ESTABLISHED | ConntrackInfo::ESTABLISHED_REPLY
                ) {
                    // SAFETY: This monitor uses the conntrack OEM slot for the cached socket UID.
                    return Some(unsafe { conn.read_oem_data1() } as u32);
                }
                None
            })
            .filter(|uid| *uid != u32::MAX)?;
        if let Some(conn) = conn.filter(|conn| !input && conn.info() == ConntrackInfo::NEW) {
            // SAFETY: The same UID cache protocol writes the slot only on outgoing NEW packets.
            unsafe { conn.write_oem_data1(u64::from(uid)) };
        }
        Some(uid)
    }
}

pub(super) fn register(module: &ThisModule) -> Result<Registration> {
    let hooks = [
        HookSpec {
            family: Family::Ipv4,
            point: Point::Input,
            priority: 1,
        },
        HookSpec {
            family: Family::Ipv4,
            point: Point::Output,
            priority: -1,
        },
        HookSpec {
            family: Family::Ipv6,
            point: Point::Input,
            priority: 1,
        },
        HookSpec {
            family: Family::Ipv6,
            point: Point::Output,
            priority: -1,
        },
    ];
    // SAFETY: Control drains all hooks before dropping state. The callback does not sleep.
    unsafe { Registration::batch(module, hooks, observe) }
}

fn observe(skb: netfilter::Packet<'_>, state: netfilter::HookState<'_>) -> Verdict {
    if let Some(network) = skb.network_offset() {
        let name = skb.device_name().unwrap_or_default();
        let input = state.point() == Some(Point::Input);
        let family = skb.family() as u8;
        let packet = Packet {
            len: skb.len() - network,
            skb_len: skb.len(),
            cpu: skb.cpu(),
            gso: skb.is_gso(),
            skb,
        };
        tracker::observe(packet, family, input, &name);
    }
    Verdict::Accept
}

pub(super) struct Report;

pub(super) fn delay() -> lunar::time::Jiffies {
    lunar::time::msecs_to_jiffies(5000)
}

impl DelayedWorkFn for Report {
    fn run(&self, work: &WorkContext<'_>) {
        tracker::flush();
        if !super::STOPPING.load(core::sync::atomic::Ordering::Acquire) {
            work.schedule(delay());
        }
    }
}

pub(crate) fn notify(data: &[u8]) {
    super::notify(2, data);
}

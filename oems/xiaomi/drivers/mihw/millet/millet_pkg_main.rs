// SPDX-License-Identifier: GPL-2.0
//! One-shot TCP UID notifications and the stock Binder source filter.
#![deny(unsafe_code)]

#[path = "ffi/package.rs"]
mod boundary;
mod ffi;

use lunar::prelude::*;

lunar::module! {
    type: MilletPkg,
    name: "millet_pkg",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi millet one-shot TCP notifications and Binder source filtering, in Rust",
    license: "GPL",
}

use lunar::netfilter::{
    Family,
    Hook,
    Packet,
    Point,
    Registration,
    Verdict, //
};

/// LOCAL_IN observer. Stock also registers LOCAL_OUT hooks at the same
/// priority that always accept without looking at the packet; they are left
/// out, which only shortens a netfilter hook listing.
struct Local<const IPV6: bool>;

impl<const IPV6: bool> Hook for Local<IPV6> {
    const FAMILY: Family = if IPV6 { Family::Ipv6 } else { Family::Ipv4 };
    const POINT: Point = Point::Input;
    const PRIORITY: i32 = 226;

    fn receive(packet: Packet<'_>) -> Verdict {
        observe(packet);
        Verdict::Accept
    }
}

fn observe(packet: Packet<'_>) {
    if packet.transport_protocol() != Some(6) {
        return;
    }
    let Some(socket) = packet.socket() else {
        return;
    };
    let listener;
    let socket = if socket.is_request() {
        listener = boundary::request_listener(&socket);
        let Some(listener) = &listener else {
            return;
        };
        listener
    } else {
        &socket
    };
    if (1u32 << (socket.state() & 31)) & 0xffff_efbf == 0 {
        return;
    }
    let Some(uid) = socket.inode_uid() else {
        return;
    };
    if uid < 10000 {
        return;
    }
    if !boundary::notify(uid) {
        match packet.family() {
            Family::Ipv4 => pr_err!("pkg_ip4_in : up report failed!\n"),
            Family::Ipv6 => pr_err!("pkg_ip6_in : up report failed!\n"),
        }
    }
}

struct MilletPkg {
    _slot: ffi::SlotRegistration,
    _hooks: [Registration; 2],
}

impl kernel::Module for MilletPkg {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        boundary::set_enabled(0);
        pr_err!("enter millet_pkg_init func!\n");
        let hooks = boundary::register_hooks().map_err(|_| {
            pr_err!("nf_register_hooks(millet hooks) error\n");
            EPERM
        })?;
        pr_err!("nf_register_hooks(millet hooks) success\n");
        let slot = boundary::register()?;
        Ok(Self {
            _slot: slot,
            _hooks: hooks,
        })
    }
}

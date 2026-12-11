// SPDX-License-Identifier: GPL-2.0
//! One-shot TCP UID notifications and the stock Binder source filter.
#![deny(unsafe_code)]

use lunar::prelude::*;

use lunar::netfilter::{
    Family,
    Hook,
    Packet,
    Point,
    Registration,
    Verdict, //
};

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MilletPkg,
    name: "millet_pkg",
    description: "Xiaomi millet one-shot TCP notifications and Binder source filtering, in Rust",
}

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
        listener = ffi::request_listener(&socket);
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
    if !ffi::notify(uid) {
        match packet.family() {
            Family::Ipv4 => pr_err!("pkg_ip4_in : up report failed!\n"),
            Family::Ipv6 => pr_err!("pkg_ip6_in : up report failed!\n"),
        }
    }
}

struct MilletPkg {
    _slot: common::ffi::SlotRegistration,
    _hooks: [Registration; 2],
}

impl lunar::Module for MilletPkg {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        ffi::set_enabled(0);
        pr_err!("enter millet_pkg_init func!\n");
        let hooks = ffi::register_hooks().map_err(|_| {
            pr_err!("nf_register_hooks(millet hooks) error\n");
            EPERM
        })?;
        pr_err!("nf_register_hooks(millet hooks) success\n");
        let slot = ffi::register()?;
        Ok(Self {
            _slot: slot,
            _hooks: hooks,
        })
    }
}

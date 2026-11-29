// SPDX-License-Identifier: GPL-2.0-only

//! Classifies outbound IPv4 ICMP unreachable packets for the Xiaomi monitor.

#![deny(unsafe_code)]

mod ffi;

use core::fmt::{
    self,
    Write, //
};
use lunar::prelude::*;

lunar::module! {
    type: IcmpFilter,
    name: "miicmpfilter",
    authors: ["LunarKernel Developers"],
    description: "icmp unreach module using netfilter hooks",
    license: "GPL v2",
    alias: ["rtnl-link-miicmpfilter"],
}

struct IcmpFilter {
    _family: ffi::Family,
}

impl Module for IcmpFilter {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _family: ffi::Family::register(module)?,
        })
    }
}

struct AddressText {
    bytes: [u8; 15],
    len: usize,
}

impl Write for AddressText {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

fn inspect(packet: lunar::netfilter::Packet<'_>, interface: &[u8]) -> Option<()> {
    if !b"wlan0".starts_with(interface) && !b"wlan1".starts_with(interface) {
        return None;
    }
    let ip = packet.read::<20>(0)?;
    let header_len = usize::from(ip[0] & 15) * 4;
    let ip_len = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
    if ip[0] >> 4 != 4
        || header_len < ip.len()
        || ip[9] != 1
        || u16::from_be_bytes([ip[6], ip[7]]) & 0x1fff != 0
        || ip_len < header_len + 36
    {
        return None;
    }
    let quoted = packet.read::<36>(header_len)?;
    if quoted[0] != 3 {
        return None;
    }
    let port = u16::from_be_bytes([quoted[30], quoted[31]]);
    let mut address = AddressText {
        bytes: [0; 15],
        len: 0,
    };
    write!(address, "{}.{}.{}.{}", ip[12], ip[13], ip[14], ip[15]).ok()?;
    ffi::notify(port, &address.bytes[..address.len], interface);
    Some(())
}

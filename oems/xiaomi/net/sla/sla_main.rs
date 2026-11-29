// SPDX-License-Identifier: GPL-2.0-only

//! SLA packet classification, consolidation, and proc control policy.

#![deny(unsafe_code)]

mod ffi;

use core::fmt::{
    self,
    Write, //
};
use lunar::prelude::*;

lunar::module! {
    type: Sla,
    name: "sla",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi SLA statistics collector",
    license: "GPL v2",
}

struct Sla {
    _driver: ffi::Driver,
}

impl Module for Sla {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _driver: ffi::Driver::start(module)?,
        })
    }
}

const PORTS: usize = 127;
const ENTRIES: u32 = 1279;

#[derive(Clone, Copy)]
struct Config {
    enable: bool,
    rate: bool,
    ports: [u16; PORTS],
    max_size: u16,
    limit_time: u16,
    voip: bool,
    voip_uid: u32,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Sample {
    timestamp: u64,
    size: u32,
    port: u16,
    direction: u8,
    discard: u8,
}

struct Interface {
    name: [u8; 16],
    buffer: ffi::Buffer,
    cursor: u32,
    previous: Option<Sample>,
    next: Option<KBox<Self>>,
}

struct State {
    config: Config,
    interfaces: Option<KBox<Interface>>,
    pending: [u64; 1024],
    inserted: u64,
    removed: u64,
    voip_address: u32,
    voip_port: u16,
}

impl State {
    const fn new() -> Self {
        let mut ports = [0; PORTS];
        ports[0] = 80;
        ports[1] = 443;
        Self {
            config: Config {
                enable: false,
                rate: false,
                ports,
                max_size: 4096,
                limit_time: 5,
                voip: false,
                voip_uid: 0,
            },
            interfaces: None,
            pending: [0; 1024],
            inserted: 0,
            removed: 0,
            voip_address: 0,
            voip_port: 0,
        }
    }

    fn find(&mut self, name: &[u8; 16]) -> Option<&mut Interface> {
        let mut current = self.interfaces.as_deref_mut();
        while let Some(iface) = current {
            if &iface.name == name {
                return Some(iface);
            }
            current = iface.next.as_deref_mut();
        }
        None
    }

    fn set_pending(&mut self, port: u16, pending: bool) -> bool {
        let word = &mut self.pending[usize::from(port / 64)];
        let mask = 1 << (port % 64);
        let was_pending = *word & mask != 0;
        if pending && !was_pending {
            *word |= mask;
            self.inserted = self.inserted.wrapping_add(1);
        } else if !pending && was_pending {
            *word &= !mask;
            self.removed = self.removed.wrapping_add(1);
        }
        was_pending
    }

    fn clear_pending(&mut self) {
        for word in &mut self.pending {
            self.removed = self.removed.wrapping_add(u64::from(word.count_ones()));
            *word = 0;
        }
    }
}

fn disable(force: bool) {
    let mut retired = ffi::with_state(|state| {
        if !force && !state.config.enable {
            return None;
        }
        state.config.enable = false;
        state.config.rate = false;
        state.clear_pending();
        core::mem::take(&mut state.interfaces)
    });
    while let Some(mut iface) = retired {
        retired = iface.next.take();
    }
}

fn add_interface(name: &[u8]) -> Result {
    if name.is_empty() || name.len() >= 16 || name.contains(&b'/') {
        return Err(EINVAL);
    }
    let mut fixed = [0; 16];
    fixed[..name.len()].copy_from_slice(name);
    if ffi::with_state(|state| state.find(&fixed).is_some()) {
        return Err(EEXIST);
    }
    let mut iface = KBox::new(
        Interface {
            name: fixed,
            buffer: ffi::Buffer::new(&fixed)?,
            cursor: 0,
            previous: None,
            next: None,
        },
        GFP_KERNEL,
    )?;
    ffi::with_state(|state| {
        iface.next = state.interfaces.take();
        state.interfaces = Some(iface);
    });
    Ok(())
}

fn decimal(text: &[u8]) -> u64 {
    text.iter()
        .take_while(|byte| byte.is_ascii_digit())
        .fold(0u64, |value, byte| {
            value.wrapping_mul(10).wrapping_add(u64::from(byte - b'0'))
        })
}

fn command(text: &[u8]) {
    let text = text.split(|byte| *byte == 0).next().unwrap_or_default();
    let split = text.iter().position(|byte| *byte == b'=');
    match split.map(|index| (&text[..index], &text[index + 1..])) {
        Some((b"iface", name)) => {
            let _ = add_interface(name);
        }
        Some((b"enable", b"0")) => disable(false),
        Some((key, value)) => ffi::with_state(|state| match (key, value) {
            (b"enable", b"1") if !state.config.enable => {
                state.clear_pending();
                state.config.enable = true;
                state.config.rate = true;
            }
            (b"rate_on", b"0" | b"1") => state.config.rate = value == b"1",
            (b"ports", _) => {
                let ports = value
                    .split(|byte| *byte == b',')
                    .filter_map(|part| u16::try_from(decimal(part)).ok().filter(|port| *port != 0));
                for (entry, port) in state.config.ports.iter_mut().zip(ports) {
                    *entry = port;
                }
            }
            (b"reset_traffic", b"1") => {
                let mut current = state.interfaces.as_deref();
                while let Some(iface) = current {
                    iface.buffer.reset();
                    current = iface.next.as_deref();
                }
            }
            (b"max_size", _) if decimal(value) >= 4096 => {
                state.config.max_size = decimal(value) as u16;
            }
            (b"limit_time", _) if decimal(value) >= 5 => {
                state.config.limit_time = decimal(value) as u16;
            }
            (b"voip_enable", b"0" | b"1") => {
                state.config.voip = value == b"1";
                if state.config.voip {
                    state.voip_address = 0;
                    state.voip_port = 0;
                }
            }
            (b"voip_uid", _) => state.config.voip_uid = decimal(value) as u32,
            _ => {}
        }),
        None => {}
    }
    if text.starts_with(b"hash_clear") {
        ffi::with_state(State::clear_pending);
    } else if text.starts_with(b"hash_print") {
        let (inserted, removed) = ffi::with_state(|state| (state.inserted, state.removed));
        pr_info!("sla hash print {}, {}\n", inserted, removed);
        for index in 0..1024 {
            let mut word = ffi::with_state(|state| state.pending[index]);
            while word != 0 {
                let port = index as u32 * 64 + word.trailing_zeros();
                let bucket = port.wrapping_mul(0x61c8_8647) >> 24;
                pr_info!(
                    "pkt_hlist_print() pkt_list[{}] local_port={}\n",
                    bucket,
                    port
                );
                word &= word - 1;
            }
        }
    }
}

fn config_text(out: &mut impl Write) -> fmt::Result {
    let config = ffi::with_state(|state| state.config);
    writeln!(
        out,
        "enable={}\nrate_on={}",
        u8::from(config.enable),
        u8::from(config.rate)
    )?;
    write!(out, "ports=")?;
    for (index, port) in config
        .ports
        .iter()
        .take_while(|port| **port != 0)
        .enumerate()
    {
        if index != 0 {
            write!(out, ",")?;
        }
        write!(out, "{}", port)?;
    }
    write!(
        out,
        "\nmax_size={}\nlimit_time={}\nvoip_enable={}\nvoip_uid={}\n",
        config.max_size,
        config.limit_time,
        u8::from(config.voip),
        config.voip_uid,
    )
}

fn voip_text(out: &mut impl Write) -> fmt::Result {
    let (address, port) = ffi::with_state(|state| {
        (
            core::mem::take(&mut state.voip_address),
            core::mem::take(&mut state.voip_port),
        )
    });
    write!(out, "{},{}", address, port)
}

fn observe(packet: ffi::Packet<'_>, name: &[u8; 16], uplink: bool, uid: u32) -> Option<()> {
    let ip = packet.read::<20>(0)?;
    let header = usize::from(ip[0] & 15) * 4;
    let total = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
    let total = if total == 0 && packet.gso {
        packet.len as usize
    } else {
        total
    };
    if ip[0] >> 4 != 4
        || header < 20
        || total > packet.len as usize
        || u16::from_be_bytes([ip[6], ip[7]]) & 0x1fff != 0
    {
        return None;
    }
    if uplink && ip[9] == 17 && total >= header + 8 && uid != u32::MAX {
        let udp = packet.read::<8>(header)?;
        let port = u16::from_be_bytes([udp[2], udp[3]]);
        ffi::with_state(|state| {
            if state.config.enable
                && state.config.voip
                && state.config.voip_uid != 0
                && state.config.voip_uid == uid
                && state.voip_address == 0
                && port != 53
            {
                state.voip_address = u32::from_ne_bytes([ip[16], ip[17], ip[18], ip[19]]);
                state.voip_port = u16::from_ne_bytes([udp[2], udp[3]]);
            }
        });
        return Some(());
    }
    if ip[9] != 6 || total < header + 20 {
        return None;
    }
    let tcp = packet.read::<20>(header)?;
    let tcp_header = usize::from(tcp[12] >> 4) * 4;
    if tcp_header < 20 || total < header + tcp_header {
        return None;
    }
    let port = if uplink {
        u16::from_be_bytes([tcp[0], tcp[1]])
    } else {
        u16::from_be_bytes([tcp[2], tcp[3]])
    };
    ffi::with_state(|state| {
        if !state.config.enable || !state.config.rate {
            return;
        }
        if total == header + tcp_header {
            if tcp[13] & 5 != 0 {
                state.set_pending(port, false);
            }
            return;
        }
        if state.find(name).is_none() {
            return;
        }
        let discard = state.set_pending(port, uplink) || uplink;
        let max_size = u32::from(state.config.max_size);
        let limit = u64::from(state.config.limit_time);
        if let Some(iface) = state.find(name) {
            if !uplink {
                iface.buffer.add(packet.skb_len);
            }
            let sample = Sample {
                timestamp: ffi::realtime_ms(),
                size: packet.skb_len.saturating_add(14),
                port,
                direction: if uplink { 1 } else { 2 },
                discard: u8::from(discard),
            };
            if let Some(previous) = &mut iface.previous {
                let combined = previous.size.saturating_add(sample.size);
                if !discard
                    && previous.discard == 0
                    && previous.port == port
                    && previous.timestamp.saturating_add(limit) >= sample.timestamp
                    && combined <= max_size
                {
                    previous.size = combined;
                    let index = (iface.cursor + ENTRIES - 1) % ENTRIES;
                    iface.buffer.publish(index, *previous, iface.cursor, true);
                    return;
                }
            }
            let next = (iface.cursor + 1) % ENTRIES;
            iface.buffer.publish(iface.cursor, sample, next, false);
            iface.cursor = next;
            iface.previous = Some(sample);
        }
    });
    Some(())
}

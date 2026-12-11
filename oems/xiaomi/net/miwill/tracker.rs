// SPDX-License-Identifier: GPL-2.0-only

//! Flow classification, UID selection, and stock notification encoding.

use lunar::prelude::*;

use crate::ffi::tracker as sys;

const FLOW_BYTES: usize = 56;
const HEADER_BYTES: usize = 12;
const FLOWS_PER_MESSAGE: usize = (u16::MAX as usize - 4 - HEADER_BYTES) / FLOW_BYTES;

#[derive(Clone, Copy)]
struct Key {
    proto: u8,
    family: u8,
    remote_port: u16,
    local_port: u16,
    remote: [u8; 16],
    local: [u8; 16],
}

impl Key {
    fn matches(self, other: Self) -> bool {
        self.family == other.family
            && self.proto == other.proto
            && self.remote_port == other.remote_port
            && self.remote == other.remote
    }

    fn encode(self, out: &mut [u8; FLOW_BYTES]) {
        out[0] = self.proto;
        put_u16(out, 2, u16::from(self.family));
        put_u16(out, 4, self.remote_port);
        put_u16(out, 6, self.local_port);
        out[8..24].copy_from_slice(&self.remote);
        out[24..40].copy_from_slice(&self.local);
    }
}

#[derive(Clone, Copy)]
struct Flow {
    key: Key,
    counters: [u32; 4],
    cpu: u32,
    order: usize,
}

impl Flow {
    fn encode(self) -> [u8; FLOW_BYTES] {
        let mut out = [0; FLOW_BYTES];
        self.key.encode(&mut out);
        for (index, counter) in self.counters.iter().enumerate() {
            put_u32(&mut out, 40 + 4 * index, *counter);
        }
        out
    }
}

struct App {
    uid: u32,
    flows: KVec<Flow>,
}

pub(crate) struct Apps(KVec<App>);

impl Apps {
    pub(crate) const fn new() -> Self {
        Self(KVec::new())
    }

    fn account(&mut self, uid: u32, key: Key, cpu: u32, length: u32, input: bool) {
        let Some(app) = self.0.iter_mut().find(|app| app.uid == uid) else {
            return;
        };
        let base = if input { 0 } else { 2 };
        if let Some(entry) = app
            .flows
            .iter_mut()
            .find(|flow| flow.cpu == cpu && flow.key.matches(key))
        {
            entry.counters[base] = entry.counters[base].wrapping_add(1);
            entry.counters[base + 1] = entry.counters[base + 1].wrapping_add(length);
            return;
        }
        let mut counters = [0; 4];
        counters[base] = 1;
        counters[base + 1] = length;
        let order = app.flows.len();
        let _ = app.flows.push(
            Flow {
                key,
                counters,
                cpu,
                order,
            },
            GFP_ATOMIC,
        );
    }
}

pub(crate) fn put_u16(out: &mut [u8], at: usize, value: u16) {
    out[at..at + 2].copy_from_slice(&value.to_ne_bytes());
}

pub(crate) fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_ne_bytes());
}

pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

pub(crate) fn set_apps(data: &[u8]) -> Result {
    if data.get(..2) != Some(&1u16.to_ne_bytes()) {
        return Err(EPERM);
    }
    let option = u16::from_ne_bytes(
        data.get(2..4)
            .ok_or(EINVAL)?
            .try_into()
            .map_err(|_| EINVAL)?,
    );
    let count = word(data, 4).ok_or(EINVAL)? as usize;
    if option == 3 {
        clear();
        return Ok(());
    }
    if option != 1 && option != 2 {
        return Ok(());
    }
    let bytes = count
        .checked_mul(4)
        .and_then(|len| len.checked_add(8))
        .ok_or(EINVAL)?;
    let uids = data.get(8..bytes).ok_or(EINVAL)?;
    sys::with_apps(|apps| {
        for bytes in uids.chunks_exact(4) {
            let uid = word(bytes, 0).ok_or(EINVAL)?;
            let found = apps.0.iter().position(|app| app.uid == uid);
            match (option, found) {
                (1, None) => apps.0.push(
                    App {
                        uid,
                        flows: KVec::new(),
                    },
                    GFP_ATOMIC,
                )?,
                (2, Some(index)) => {
                    let _ = apps.0.remove(index);
                }
                _ => {}
            }
        }
        Ok(())
    })
}

pub(crate) fn clear() {
    drop(sys::with_apps(|apps| core::mem::take(&mut apps.0)));
}

fn excluded_ipv4(addr: [u8; 16]) -> bool {
    matches!(
        addr[..4],
        [10 | 127 | 224..=239, ..]
            | [172, 16..=31, ..]
            | [169, 254, ..]
            | [192, 168, ..]
            | [255, 255, 255, 255]
    )
}

pub(crate) fn observe(packet: sys::Packet<'_>, family: u8, input: bool, mark: u32) -> Option<()> {
    let (proto, mut source, mut dest, header_len, len) = match family {
        2 => {
            let ip = packet.read::<20>(0)?;
            let ihl = usize::from(ip[0] & 15) * 4;
            let total = usize::from(u16::from_be_bytes([ip[2], ip[3]]));
            if ip[0] >> 4 != 4 || ihl < 20 || u16::from_be_bytes([ip[6], ip[7]]) & 0x1fff != 0 {
                return None;
            }
            let mut src = [0; 16];
            let mut dst = [0; 16];
            src[..4].copy_from_slice(&ip[12..16]);
            dst[..4].copy_from_slice(&ip[16..20]);
            (ip[9], src, dst, ihl, total)
        }
        10 => {
            let ip = packet.read::<40>(0)?;
            if ip[0] >> 4 != 6 {
                return None;
            }
            let total = 40 + usize::from(u16::from_be_bytes([ip[4], ip[5]]));
            (
                ip[6],
                ip[8..24].try_into().ok()?,
                ip[24..40].try_into().ok()?,
                40,
                total,
            )
        }
        _ => return None,
    };
    let transport_min = match proto {
        6 => 20,
        17 => 8,
        _ => return None,
    };
    let len = if packet.gso && (len == 0 || (family == 10 && len == 40)) {
        packet.len as usize
    } else {
        len
    };
    if len > packet.len as usize || len < header_len + transport_min {
        return None;
    }
    let ports = packet.read::<4>(header_len)?;
    let mut source_port = u16::from_be_bytes([ports[0], ports[1]]);
    let mut dest_port = u16::from_be_bytes([ports[2], ports[3]]);
    if input {
        core::mem::swap(&mut source, &mut dest);
        core::mem::swap(&mut source_port, &mut dest_port);
    }
    if family == 2 && excluded_ipv4(dest) {
        return None;
    }
    let key = Key {
        proto,
        family,
        remote_port: dest_port,
        local_port: source_port,
        remote: dest,
        local: source,
    };
    if input && proto == 17 {
        if mark & 0x0100_0000 != 0 {
            sys::with_apps(|apps| {
                if let Some(uid) = apps.0.first().map(|app| app.uid) {
                    apps.account(uid, key, packet.cpu, packet.skb_len, input);
                }
            });
        }
    } else {
        let uid = packet.uid()?;
        sys::with_apps(|apps| apps.account(uid, key, packet.cpu, packet.skb_len, input));
    }
    Some(())
}

pub(crate) fn flush() {
    let batch = sys::with_apps(|apps| {
        let mut batch = KVec::new();
        for app in apps.0.iter_mut().filter(|app| !app.flows.is_empty()) {
            batch.reserve(1, GFP_ATOMIC).ok()?;
            batch
                .push(
                    App {
                        uid: app.uid,
                        flows: core::mem::take(&mut app.flows),
                    },
                    GFP_ATOMIC,
                )
                .ok()?;
        }
        Some(batch)
    });
    if let Some(mut batch) = batch {
        batch.sort_unstable_by_key(|app| app.flows.iter().map(|entry| entry.cpu).min());
        for app in batch.into_iter() {
            send(app);
        }
    }
}

fn send(mut app: App) {
    app.flows
        .sort_unstable_by_key(|entry| (entry.cpu, entry.order));
    let mut merged: KVec<Flow> = KVec::new();
    for entry in app.flows.into_iter() {
        if let Some(aggregate) = merged
            .iter_mut()
            .find(|aggregate| aggregate.key.matches(entry.key))
        {
            for (total, count) in aggregate.counters.iter_mut().zip(entry.counters) {
                *total = total.wrapping_add(count);
            }
        } else if merged.push(entry, GFP_KERNEL).is_err() {
            return;
        }
    }
    for chunk in merged.chunks(FLOWS_PER_MESSAGE) {
        let mut message = KVec::new();
        let count = chunk.len();
        if message
            .reserve(HEADER_BYTES + count * FLOW_BYTES, GFP_KERNEL)
            .is_err()
        {
            return;
        }
        let mut header = [0; HEADER_BYTES];
        put_u16(&mut header, 0, 1);
        put_u32(&mut header, 4, app.uid);
        put_u16(&mut header, 8, count as u16);
        if message.extend_from_slice(&header, GFP_KERNEL).is_err() {
            return;
        }
        for entry in chunk {
            if message
                .extend_from_slice(&entry.encode(), GFP_KERNEL)
                .is_err()
            {
                return;
            }
        }
        sys::notify(&message);
    }
}

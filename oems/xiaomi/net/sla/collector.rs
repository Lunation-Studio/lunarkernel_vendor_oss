// SPDX-License-Identifier: GPL-2.0-only

//! Packet classification and consolidation into the per-interface sample rings.

use crate::{
    ffi,
    Sample,
    ENTRIES, //
};

pub(crate) fn observe(
    packet: ffi::Packet<'_>,
    name: &[u8; 16],
    uplink: bool,
    uid: u32,
) -> Option<()> {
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

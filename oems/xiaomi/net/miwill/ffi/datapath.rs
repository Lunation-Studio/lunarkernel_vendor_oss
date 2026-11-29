// SPDX-License-Identifier: GPL-2.0-only

//! Packet ownership, link statistics, and management timer callbacks.

use core::{
    mem::offset_of,
    ptr::NonNull, //
};
use lunar::{
    bindings::{
        net_device,
        rtnl_link_stats64,
        sk_buff,
        CONFIG_HZ,
        PACKET_MULTICAST, //
    },
    ffi::c_ulong,
    netdev::{
        rx_handler::{
            Continue,
            Handler,
            Outcome, //
        },
        TxStatus, //
    },
    skb::{
        OwnedSkb,
        RxSkb, //
    },
    sync::rcu,
    time::{
        Timer,
        TimerOwner, //
    }, //
};

use super::{
    control,
    device::Priv,
    port::Port, //
};
use crate::{
    mode::{
        self,
        Mode, //
    },
    protocol::{
        self,
        Action, //
    }, //
};

const ETHER_TYPE: u16 = 0xeee1;
const ETH_HEADER: usize = 14;
const HEADER: usize = 8;
const FRAME: usize = ETH_HEADER + HEADER;

pub(super) unsafe extern "C" fn stats64(dev: *mut net_device, stats: *mut rtnl_link_stats64) {
    // SAFETY: The callback runs on an initialized MiWiLL device and owns the output exclusively.
    let (link, stats) = unsafe { (Priv::of(dev), &mut *stats) };
    let totals = link.link.stats.totals();
    stats.rx_packets = stats.rx_packets.wrapping_add(totals.rx_packets);
    stats.rx_bytes = stats.rx_bytes.wrapping_add(totals.rx_bytes);
    stats.multicast = stats.multicast.wrapping_add(totals.multicast);
    stats.tx_packets = stats.tx_packets.wrapping_add(totals.tx_packets);
    stats.tx_bytes = stats.tx_bytes.wrapping_add(totals.tx_bytes);
    stats.rx_dropped = stats.rx_dropped.wrapping_add(totals.rx_dropped);
    stats.tx_dropped = stats.tx_dropped.wrapping_add(totals.tx_dropped);
    stats.rx_nohandler = stats.rx_nohandler.wrapping_add(totals.rx_nohandler);
}

/// Adds the MiWiLL header: the mode's next header, or a PASS header without a mode.
fn encapsulate(skb: &mut OwnedSkb, mode: Option<Mode>) -> bool {
    if !skb.prepare_head(ETH_HEADER as u32, HEADER as u32) {
        return false;
    }
    let mut inner = [0; 2];
    if !skb.view().copy_bits(12, &mut inner) {
        return false;
    }
    let header = match mode {
        Some(mode) => mode.header(inner),
        None => protocol::header(protocol::PASS, 0, 0, inner),
    };
    // SAFETY: prepare_head made both the pushed headroom and the existing L2 header writable.
    unsafe {
        if !skb.push(&[0; HEADER])
            || !skb.write_head(12, &ETHER_TYPE.to_be_bytes())
            || !skb.write_head(ETH_HEADER as i32, &header)
        {
            return false;
        }
        skb.reset_mac();
    }
    skb.set_protocol(ETHER_TYPE);
    skb.set_priority(7);
    true
}

fn send_port(link: &Priv, port: &Port, mut skb: OwnedSkb) -> bool {
    let lower = port.lower();
    let gateway = link.link.gateway();
    let source = lower.ethernet_address().unwrap_or_default();
    let upper = link.device().ethernet_address().unwrap_or_default();
    // SAFETY: The constructed or copied skb owns a writable linear frame header, including the
    // tail of the source address field.
    let written = unsafe {
        skb.write_head(0, &gateway)
            && skb.write_head(6, &source)
            && skb.write_head((ETH_HEADER + 4) as i32, &upper[4..])
    };
    written && lower.transmit(skb) == 0
}

fn send_first(link: &Priv, rcu: &rcu::Guard, skb: OwnedSkb) -> bool {
    match link.ports.iter(rcu).find(|port| port.txable()) {
        Some(port) => send_port(link, port, skb),
        None => false,
    }
}

fn send_all(link: &Priv, rcu: &rcu::Guard, mode: Mode, mut skb: OwnedSkb) -> bool {
    if !encapsulate(&mut skb, Some(mode)) {
        return false;
    }
    for port in link.ports.iter(rcu).filter(|port| port.txable()) {
        if let Some(copy) = skb.try_copy() {
            send_port(link, port, copy);
        }
    }
    // Stock counts the frame as sent even when no port could take it.
    true
}

pub(super) unsafe extern "C" fn transmit(skb: *mut sk_buff, dev: *mut net_device) -> TxStatus {
    // SAFETY: The kernel transfers the TX descriptor and pins the initialized MiWiLL device.
    let (mut skb, link) = unsafe {
        (
            OwnedSkb::from_raw(NonNull::new_unchecked(skb)),
            Priv::of(dev),
        )
    };
    let len = skb.view().len();
    let rcu = rcu::read_lock();
    let success = if protocol::pass(skb.view().mark()) {
        if encapsulate(&mut skb, None) {
            send_first(link, &rcu, skb)
        } else {
            drop(skb);
            false
        }
    } else if let Some(mode) = link.link.mode.get() {
        send_all(link, &rcu, mode, skb)
    } else {
        // Without a mode, stock drops everything but PASS-marked frames.
        drop(skb);
        false
    };
    drop(rcu);
    link.link.stats.tx(success, len);
    TxStatus::OK
}

fn decap(skb: &mut OwnedSkb, header: &[u8; HEADER]) -> bool {
    if !skb.prepare_head(HEADER as u32, ETH_HEADER as u32) {
        return false;
    }
    let protocol = u16::from_be_bytes([header[6], header[7]]);
    // SAFETY: Receive verified the initialized MAC header. prepare_head preserves it and makes
    // the header writable. The new packet header begins in initialized packet data after pull.
    unsafe {
        let Some(addresses) = skb.read_headroom::<12>(ETH_HEADER) else {
            return false;
        };
        if !skb.write_head(HEADER as i32 - ETH_HEADER as i32, &addresses)
            || !skb.pull_rcsum(HEADER as u32)
            || !skb.write_head(-2, &protocol.to_be_bytes())
        {
            return false;
        }
        skb.set_headers(-(ETH_HEADER as i32), 0, 0, true);
    }
    skb.set_protocol(protocol);
    skb.clear_rx_checksum();
    true
}

fn deduplicate(mode: Mode, skb: &mut OwnedSkb) -> bool {
    let mut header = [0; HEADER];
    let tick = mode::elapsed() / u64::from(CONFIG_HZ / 4);
    skb.view().copy_bits(0, &mut header)
        && !mode.duplicate(u16::from_be_bytes([header[2], header[3]]), tick)
        && decap(skb, &header)
}

pub(super) struct Receive;

impl Handler for Receive {
    type Data = Port;

    fn receive(port: NonNull<Port>, incoming: RxSkb<'_>) -> Outcome<'_> {
        // SAFETY: The RX registration keeps the port live until unregistration drains RCU.
        let link = unsafe { port.as_ref() }.link();
        let stats = &link.link.stats;
        if incoming.view().protocol() != ETHER_TYPE {
            stats.rx_nohandler();
            return Outcome::Pass(incoming);
        }
        match incoming.unshare().and_then(|skb| receive_frame(link, skb)) {
            Some(mut skb) => {
                // SAFETY: The upper device outlives its ports and the skb is exclusively owned.
                unsafe { skb.set_device(link.device()) };
                skb.or_mark(0x0100_0000);
                let multicast = skb.view().packet_type() == PACKET_MULTICAST as u8;
                stats.rx(skb.view().len(), multicast);
                Outcome::Continue(Continue::Another, skb)
            }
            None => {
                stats.rx_dropped();
                Outcome::Consumed
            }
        }
    }
}

/// Returns the frame to deliver on the link, or consumes it.
fn receive_frame(link: &Priv, mut skb: OwnedSkb) -> Option<OwnedSkb> {
    let mut bytes = [0; HEADER + 4];
    let len = (skb.view().len() as usize).min(bytes.len());
    if !skb.view().has_ether_header() || !skb.view().copy_bits(0, &mut bytes[..len]) {
        skb.free_rx();
        return None;
    }
    let mode = link.link.mode.get();
    match protocol::action(&bytes[..len], mode == Some(Mode::Redundancy)) {
        Action::Decap if decap(&mut skb, bytes[..HEADER].try_into().ok()?) => return Some(skb),
        Action::Deduplicate if deduplicate(Mode::Redundancy, &mut skb) => return Some(skb),
        // Without a mode, stock passes the frame up still encapsulated.
        Action::Mode => return Some(skb),
        Action::Address(address) => {
            let ip = u32::from_ne_bytes(address);
            link.link.learn_gateway_ip(ip);
            control::notify_ip(ip);
        }
        Action::Reset => control::notify_reset(2),
        _ => (),
    }
    skb.free_rx();
    None
}

/// Sends a management frame of `subtype` on the first port that can transmit.
pub(super) fn management(link: &Priv, subtype: u8) {
    let ip = link.link.gateway_ip();
    let first = link.link.port_mac(1);
    let second = link.link.port_mac(2);
    let len = FRAME + if subtype == 1 { 12 } else { 4 };
    // SAFETY: The device is live. The skb is a fresh linear allocation with room for the frame.
    unsafe {
        let Some(mut skb) = OwnedSkb::allocate(link.device(), len as u32) else {
            return;
        };
        let mut frame = [0; FRAME + 12];
        if subtype == 1 {
            frame[FRAME..FRAME + 6].copy_from_slice(&first);
            frame[FRAME + 6..].copy_from_slice(&second);
        } else {
            frame[FRAME..len].copy_from_slice(&ip.to_ne_bytes());
        }
        frame[12..ETH_HEADER].copy_from_slice(&ETHER_TYPE.to_be_bytes());
        frame[ETH_HEADER..FRAME].copy_from_slice(&protocol::management_header(subtype));
        if !skb.append(&frame[..len]) {
            return;
        }
        skb.set_headers(0, FRAME as i32, FRAME as i32, false);
        skb.set_protocol(ETHER_TYPE);
        let rcu = rcu::read_lock();
        send_first(link, &rcu, skb);
    }
}

// SAFETY: OFFSET locates the embedded timer. ndo_init initializes it in the address-stable
// netdev private area, and ndo_uninit shuts it down before the area can be freed.
unsafe impl TimerOwner for Priv {
    const OFFSET: usize = offset_of!(Priv, timer);

    fn expire(owner: NonNull<Self>, timer: &Timer<Self>) {
        // SAFETY: The timer core retains the owner through the callback.
        let link = unsafe { owner.as_ref() };
        if !link.link.running() {
            return;
        }
        if link.link.next_request() > 3 {
            control::notify_reset(1);
        }
        management(link, 1);
        if link.link.running() {
            timer.arm_after(10 * CONFIG_HZ as c_ulong);
        }
    }
}

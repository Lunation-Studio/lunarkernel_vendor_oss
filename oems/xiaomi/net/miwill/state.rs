// SPDX-License-Identifier: GPL-2.0-only

//! Per-link state that the data path, the timer and the netlink control share.

use core::sync::atomic::{
    AtomicBool,
    AtomicU32,
    AtomicU64,
    Ordering, //
};

use crate::mode::ModeCell;

/// Link counters reported by `ndo_get_stats64`.
pub(crate) struct Stats {
    rx_packets: AtomicU64,
    rx_bytes: AtomicU64,
    rx_multicast: AtomicU64,
    tx_packets: AtomicU64,
    tx_bytes: AtomicU64,
    // Stock kept 32-bit drop counters per CPU and summed them into 64 bits.
    // One 64-bit counter per link gives the same total until a single stock
    // CPU counter would have wrapped, and never wraps itself.
    rx_dropped: AtomicU64,
    tx_dropped: AtomicU64,
    rx_nohandler: AtomicU64,
}

/// A copy of the counters.
pub(crate) struct Totals {
    pub(crate) rx_packets: u64,
    pub(crate) rx_bytes: u64,
    pub(crate) multicast: u64,
    pub(crate) tx_packets: u64,
    pub(crate) tx_bytes: u64,
    pub(crate) rx_dropped: u64,
    pub(crate) tx_dropped: u64,
    pub(crate) rx_nohandler: u64,
}

impl Stats {
    const fn new() -> Self {
        Self {
            rx_packets: AtomicU64::new(0),
            rx_bytes: AtomicU64::new(0),
            rx_multicast: AtomicU64::new(0),
            tx_packets: AtomicU64::new(0),
            tx_bytes: AtomicU64::new(0),
            rx_dropped: AtomicU64::new(0),
            tx_dropped: AtomicU64::new(0),
            rx_nohandler: AtomicU64::new(0),
        }
    }

    /// Counts a transmitted frame, or a dropped one.
    pub(crate) fn tx(&self, success: bool, len: u32) {
        if success {
            self.tx_packets.fetch_add(1, Ordering::Relaxed);
            self.tx_bytes.fetch_add(u64::from(len), Ordering::Relaxed);
        } else {
            self.tx_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Counts a frame delivered to the stack on the link.
    pub(crate) fn rx(&self, len: u32, multicast: bool) {
        self.rx_packets.fetch_add(1, Ordering::Relaxed);
        self.rx_bytes.fetch_add(u64::from(len), Ordering::Relaxed);
        self.rx_multicast
            .fetch_add(u64::from(multicast), Ordering::Relaxed);
    }

    pub(crate) fn rx_dropped(&self) {
        self.rx_dropped.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn rx_nohandler(&self) {
        self.rx_nohandler.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn totals(&self) -> Totals {
        Totals {
            rx_packets: self.rx_packets.load(Ordering::Relaxed),
            rx_bytes: self.rx_bytes.load(Ordering::Relaxed),
            multicast: self.rx_multicast.load(Ordering::Relaxed),
            tx_packets: self.tx_packets.load(Ordering::Relaxed),
            tx_bytes: self.tx_bytes.load(Ordering::Relaxed),
            rx_dropped: self.rx_dropped.load(Ordering::Relaxed),
            tx_dropped: self.tx_dropped.load(Ordering::Relaxed),
            rx_nohandler: self.rx_nohandler.load(Ordering::Relaxed),
        }
    }
}

/// The state of one MiWiLL link apart from its lower ports.
pub(crate) struct Link {
    pub(crate) stats: Stats,
    pub(crate) mode: ModeCell,
    gateway_mac: AtomicU64,
    port_mac: [AtomicU64; 2],
    gateway_ip: AtomicU32,
    requests: AtomicU32,
    running: AtomicBool,
}

fn pack(address: &[u8; 6]) -> u64 {
    let mut bytes = [0; 8];
    bytes[..6].copy_from_slice(address);
    u64::from_ne_bytes(bytes)
}

fn unpack(value: u64) -> [u8; 6] {
    let mut address = [0; 6];
    address.copy_from_slice(&value.to_ne_bytes()[..6]);
    address
}

impl Link {
    pub(crate) const fn new() -> Self {
        Self {
            stats: Stats::new(),
            mode: ModeCell::new(),
            gateway_mac: AtomicU64::new(0),
            port_mac: [AtomicU64::new(0), AtomicU64::new(0)],
            gateway_ip: AtomicU32::new(0),
            requests: AtomicU32::new(0),
            running: AtomicBool::new(false),
        }
    }

    pub(crate) fn gateway(&self) -> [u8; 6] {
        unpack(self.gateway_mac.load(Ordering::Relaxed))
    }

    pub(crate) fn set_gateway(&self, address: &[u8; 6]) {
        self.gateway_mac.store(pack(address), Ordering::Relaxed);
    }

    /// The address of the lower port last attached on `band` (1 or 2).
    pub(crate) fn port_mac(&self, band: u8) -> [u8; 6] {
        unpack(self.port_mac[usize::from(band - 1)].load(Ordering::Relaxed))
    }

    pub(crate) fn set_port_mac(&self, band: u8, address: &[u8; 6]) {
        self.port_mac[usize::from(band - 1)].store(pack(address), Ordering::Relaxed);
    }

    /// The gateway IPv4 address from the last management frame, in wire byte order.
    pub(crate) fn gateway_ip(&self) -> u32 {
        self.gateway_ip.load(Ordering::Relaxed)
    }

    /// Records the gateway address that a management reply carried.
    pub(crate) fn learn_gateway_ip(&self, ip: u32) {
        self.requests.store(0, Ordering::Relaxed);
        self.gateway_ip.store(ip, Ordering::Relaxed);
    }

    pub(crate) fn reset_requests(&self) {
        self.requests.store(0, Ordering::Relaxed);
    }

    /// Counts an unanswered management request. Stock truncates the count to a byte.
    pub(crate) fn next_request(&self) -> u8 {
        self.requests
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1) as u8
    }

    pub(crate) fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub(crate) fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::Relaxed);
    }
}

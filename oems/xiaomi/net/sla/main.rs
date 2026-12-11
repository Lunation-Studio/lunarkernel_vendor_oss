// SPDX-License-Identifier: GPL-2.0-only

//! SLA statistics collector: the state that the packet path and the proc control share.

#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;

mod collector;
mod proc;

lunar::module! {
    type: Sla,
    name: "sla",
    description: "Xiaomi SLA statistics collector",
    license: "GPL v2",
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

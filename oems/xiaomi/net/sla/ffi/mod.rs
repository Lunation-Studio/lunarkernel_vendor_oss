// SPDX-License-Identifier: GPL-2.0-only

//! SLA proc nodes and network hook lifetime management.

#![allow(unsafe_code)]

use core::sync::atomic::{
    AtomicPtr,
    Ordering, //
};

use lunar::time::{
    ClockSource,
    RealTime, //
};

use lunar::{
    bindings,
    netfilter::{
        self,
        Family,
        HookSpec,
        Point,
        Registration,
        Verdict, //
    },
    prelude::*,
    sync::StaticSpin, //
};

use crate::State;

pub(crate) use proc::Buffer;

mod proc;

pub(crate) struct Driver {
    config: Option<proc::Node>,
    hook: Option<Registration>,
    _voip: proc::Node,
    _root: proc::Node,
}

impl Driver {
    pub(crate) fn start(module: &ThisModule) -> Result<Self> {
        STATE.init(c"sla_state")?;
        proc::init()?;
        let root = proc::Node::root(c"sla")?;
        let voip = proc::voip(root.raw())?;
        let hooks = [
            HookSpec {
                family: Family::Ipv4,
                point: Point::PreRouting,
                priority: -198,
            },
            HookSpec {
                family: Family::Ipv4,
                point: Point::PostRouting,
                priority: i32::MAX,
            },
        ];
        // SAFETY: Driver unregisters before clearing state; the observer is non-sleeping.
        let hook = unsafe { Registration::batch(module, hooks, observe) }?;
        let mut owner = Self {
            config: None,
            hook: Some(hook),
            _voip: voip,
            _root: root,
        };
        ROOT.store(owner._root.raw(), Ordering::Release);
        owner.config = Some(proc::config(owner._root.raw())?);
        Ok(owner)
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        drop(self.config.take());
        drop(self.hook.take());
        crate::proc::disable(true);
        ROOT.store(core::ptr::null_mut(), Ordering::Release);
    }
}

pub(crate) struct Packet<'a> {
    skb: netfilter::Packet<'a>,
    pub(crate) len: u32,
    pub(crate) skb_len: u32,
    pub(crate) gso: bool,
}

impl Packet<'_> {
    pub(crate) fn read<const N: usize>(&self, offset: usize) -> Option<[u8; N]> {
        self.skb.read(offset)
    }
}

static STATE: StaticSpin<State, true> = StaticSpin::new(State::new());

static ROOT: AtomicPtr<bindings::proc_dir_entry> = AtomicPtr::new(core::ptr::null_mut());

pub(crate) fn with_state<T>(run: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(run)
}

pub(crate) fn realtime_ms() -> u64 {
    RealTime::ktime_get() as u64 / 1_000_000
}

fn observe(skb: netfilter::Packet<'_>, state: netfilter::HookState<'_>) -> Verdict {
    let uplink = state.point() == Some(Point::PostRouting);
    if let (Some(offset), Some(name)) = (skb.network_offset(), state.device_name(uplink)) {
        let uid = skb
            .socket()
            .and_then(|socket| socket.owner_uid(false))
            .unwrap_or(u32::MAX);
        let packet = Packet {
            len: skb.len() - offset,
            skb_len: skb.len(),
            gso: skb.is_gso(),
            skb,
        };
        crate::collector::observe(packet, &name, uplink, uid);
    }
    Verdict::Accept
}

// SPDX-License-Identifier: GPL-2.0-only

//! Netfilter batch and report worker owned by the device lifecycle.

use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};
use lunar::{
    netfilter::{
        self,
        Family,
        HookSpec,
        Point,
        Registration,
        Verdict, //
    },
    prelude::*,
    sync::{
        StaticMutex,
        StaticSpin, //
    },
    workqueue::{
        DelayedWork,
        DelayedWorkFn,
        WorkContext, //
    }, //
};

use crate::tracker;

static APPS: StaticSpin<tracker::Apps> = StaticSpin::new(tracker::Apps::new());
static FLOW: StaticMutex<Option<Flow>> = StaticMutex::new(None);
static STOPPING: AtomicBool = AtomicBool::new(false);

struct Flow {
    _hook: Registration,
    _report: DelayedWork<Report>,
}

pub(super) fn init() -> Result {
    APPS.init(c_str!("miwill_apps"))?;
    FLOW.init(c_str!("miwill_flow"))
}

pub(crate) fn with_apps<T>(call: impl FnOnce(&mut tracker::Apps) -> T) -> T {
    APPS.with(call)
}

pub(crate) struct Packet<'a> {
    skb: netfilter::Packet<'a>,
    pub(crate) len: u32,
    pub(crate) skb_len: u32,
    pub(crate) cpu: u32,
    pub(crate) gso: bool,
}

impl Packet<'_> {
    pub(crate) fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.skb.read(at)
    }

    pub(crate) fn uid(&self) -> Option<u32> {
        self.skb
            .full_socket()?
            .owner_uid(true)
            .filter(|uid| *uid != u32::MAX)
    }
}

fn observe(skb: netfilter::Packet<'_>, state: netfilter::HookState<'_>) -> Verdict {
    if let Some(network) = skb.network_offset() {
        let family = skb.family() as u8;
        let input = state.point() == Some(Point::Input);
        let mark = skb.mark();
        let packet = Packet {
            len: skb.len() - network,
            skb_len: skb.len(),
            cpu: skb.cpu(),
            gso: skb.is_gso(),
            skb,
        };
        tracker::observe(packet, family, input, mark);
    }
    Verdict::Accept
}

struct Report;

fn delay() -> lunar::time::Jiffies {
    lunar::time::msecs_to_jiffies(30000)
}

impl DelayedWorkFn for Report {
    fn run(&self, work: &WorkContext<'_>) {
        tracker::flush();
        if !STOPPING.load(Ordering::Acquire) {
            work.schedule(delay());
        }
    }
}

pub(super) struct Owner;

impl Owner {
    pub(super) fn start() -> Result<Self> {
        let hooks = [
            HookSpec {
                family: Family::Ipv4,
                point: Point::Input,
                priority: 1,
            },
            HookSpec {
                family: Family::Ipv4,
                point: Point::Output,
                priority: -1,
            },
            HookSpec {
                family: Family::Ipv6,
                point: Point::Input,
                priority: 1,
            },
            HookSpec {
                family: Family::Ipv6,
                point: Point::Output,
                priority: -1,
            },
        ];
        FLOW.lock().and_then(|mut slot| {
            let report = DelayedWork::new(Report, None)?;
            // SAFETY: Owner drains the registration before module exit. Observe cannot sleep.
            let hook = unsafe { Registration::batch(&crate::THIS_MODULE, hooks, observe) }?;
            report.schedule(delay());
            *slot = Some(Flow {
                _hook: hook,
                _report: report,
            });
            Ok(Self)
        })
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        STOPPING.store(true, Ordering::Release);
        if let Ok(mut slot) = FLOW.lock() {
            drop(slot.take());
        }
        tracker::clear();
    }
}

pub(crate) fn notify(data: &[u8]) {
    super::control::notify(9, data);
}

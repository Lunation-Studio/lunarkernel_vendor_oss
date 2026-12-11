// SPDX-License-Identifier: GPL-2.0-only

//! Family, power notifier, and work lifetime management.

#![allow(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};

#[cfg(CONFIG_PM_SLEEP)]
use lunar::error::to_result;

use lunar::time::{
    BootTime,
    ClockSource, //
};

use lunar::{
    bindings,
    genl::{
        self,
        Allocation,
        Attr,
        Command,
        Config,
        MulticastGroup,
        Policy,
        Request, //
    },
    netfilter,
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

use crate::limiter;

pub(crate) mod tracker;

lunar::module_version! {
    minet {
        version: c"1.0",
    },
}

pub(crate) struct Control {
    family: Option<genl::Registration>,
    resume: Option<Resume>,
    hook: Option<netfilter::Registration>,
    reporter: Option<DelayedWork<tracker::Report>>,
}

impl Control {
    pub(crate) fn start(module: &ThisModule) -> Result<Self> {
        CONTROL.init(c"minet_control")?;
        FLOW.init(c"minet_flow")?;
        IDLE.init(c"minet_idle")?;
        let mut owner = Self {
            family: None,
            resume: None,
            hook: None,
            reporter: None,
        };
        let idle = DelayedWork::new(Idle, None)?;
        IDLE.with(|slot| *slot = Some(idle));
        // SAFETY: The owner stops commands and drops the family after draining its producers.
        owner.family = Some(unsafe { FAMILY.register(module) }?);
        owner.resume = Some(Resume::new()?);
        owner.hook = Some(tracker::register(module)?);
        let reporter = DelayedWork::new(tracker::Report, None)?;
        reporter.schedule(tracker::delay());
        owner.reporter = Some(reporter);
        let _lock = CONTROL.lock()?;
        STOPPING.store(false, Ordering::Release);
        limiter::start();
        Ok(owner)
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        if let Ok(_lock) = CONTROL.lock() {
            STOPPING.store(true, Ordering::Release);
        }
        drop(self.hook.take());
        drop(self.reporter.take());
        crate::tracker::clear();
        drop(self.resume.take());
        let idle = IDLE.with(Option::take);
        drop(idle);
        drop(self.family.take());
        limiter::stop();
    }
}

struct Resume(#[cfg(CONFIG_PM_SLEEP)] KBox<lunar::raw::Opaque<bindings::notifier_block>>);

// SAFETY: Moving the owner does not move the allocation. The notifier chain synchronizes removal.
#[cfg(CONFIG_PM_SLEEP)]
unsafe impl Send for Resume {}

// SAFETY: Shared access cannot touch the block. The notifier chain serializes its use in C.
#[cfg(CONFIG_PM_SLEEP)]
unsafe impl Sync for Resume {}

impl Resume {
    fn new() -> Result<Self> {
        #[cfg(CONFIG_PM_SLEEP)]
        {
            let block = KBox::new(
                lunar::raw::Opaque::new(bindings::notifier_block {
                    notifier_call: Some(resume),
                    ..Default::default()
                }),
                GFP_KERNEL,
            )?;
            // SAFETY: The heap allocation remains pinned until synchronous notifier removal.
            to_result(unsafe { bindings::register_pm_notifier(block.get()) })?;
            Ok(Self(block))
        }
        #[cfg(not(CONFIG_PM_SLEEP))]
        Ok(Self())
    }
}

#[cfg(CONFIG_PM_SLEEP)]
impl Drop for Resume {
    fn drop(&mut self) {
        // SAFETY: This owner registered the pinned block and drains it before releasing it.
        unsafe { bindings::unregister_pm_notifier(self.0.get()) };
    }
}

struct Idle;

impl DelayedWorkFn for Idle {
    fn run(&self, _: &WorkContext<'_>) {
        if !STOPPING.load(Ordering::Acquire) {
            limiter::expired();
        }
    }
}

pub(crate) struct Reply<'a>(&'a Request<'a>);

impl Reply<'_> {
    pub(crate) fn send(&self, attr: u8, data: &[u8]) {
        let attrs = [Attr {
            id: u16::from(attr),
            data,
        }];
        let _ = self.0.reply(7, if data.is_empty() { &[] } else { &attrs });
    }
}

static FAMILY: genl::Family = genl::Family::new(Config {
    name: c"minet_genl",
    version: 1,
    policy: &[const { Policy::unspecified(0) }; 5],
    reserved_start: 8,
    all_namespaces: false,
    commands: &[
        Command::legacy_admin(1, dispatch),
        Command::legacy_admin(3, dispatch),
        Command::legacy_admin(5, dispatch),
        Command::legacy_admin(6, dispatch),
    ],
    groups: &[MulticastGroup::const_new(c"minet_event")],
});

static STOPPING: AtomicBool = AtomicBool::new(true);

static CONTROL: StaticMutex<()> = StaticMutex::new(());

static IDLE: StaticSpin<Option<DelayedWork<Idle>>> = StaticSpin::new(None);

static FLOW: StaticSpin<(crate::tracker::Apps, limiter::Limiter)> =
    StaticSpin::new((crate::tracker::Apps::new(), limiter::Limiter::new()));

#[cfg(CONFIG_PM_SLEEP)]
extern "C" fn resume(
    _: *mut bindings::notifier_block,
    event: c_ulong,
    _: *mut lunar::ffi::c_void,
) -> i32 {
    if event == bindings::PM_POST_SUSPEND as _ || event == bindings::PM_POST_HIBERNATION as _ {
        schedule_idle(0);
    }
    0
}

pub(crate) fn schedule_idle(after: u64) {
    if STOPPING.load(Ordering::Acquire) {
        return;
    }
    let delay = if after == 0 {
        0
    } else {
        // SAFETY: Converting a nanosecond count has no context or lifetime requirements.
        unsafe { bindings::nsecs_to_jiffies(after) }.saturating_add(1)
    };
    IDLE.with(|work| {
        if let Some(work) = work {
            work.reschedule(delay);
        }
    });
}

pub(crate) fn boottime() -> u64 {
    BootTime::ktime_get() as u64
}

pub(crate) fn with_limiter<T>(call: impl FnOnce(&mut limiter::Limiter) -> T) -> T {
    FLOW.with(|(_, limiter)| call(limiter))
}

pub(crate) fn idle_event(data: &[u8; 48]) {
    notify(4, data);
}

fn notify(cmd: u8, data: &[u8]) {
    let _ = FAMILY.multicast(cmd, 0, &[Attr { id: 1, data }], Allocation::Atomic);
}

fn dispatch(request: &Request<'_>) -> Result {
    let _lock = CONTROL.lock()?;
    let Some(data) = request
        .attr(1)
        .filter(|_| !STOPPING.load(Ordering::Acquire))
    else {
        return Ok(());
    };
    let reply = Reply(request);
    match request.command() {
        1 => crate::tracker::set_apps(data),
        3 => {
            limiter::enable(data, &reply);
            Ok(())
        }
        5 => limiter::set_list(data),
        6 => limiter::dump(&reply),
        _ => Err(EINVAL),
    }
}

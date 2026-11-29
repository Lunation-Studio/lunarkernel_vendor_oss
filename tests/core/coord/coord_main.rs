// SPDX-License-Identifier: GPL-2.0

//! Test fixture for the read-only layer of the lunar core, built into the kernel.
//!
//! At init it publishes `/sys/kernel/lunar/test/coord/stats`, subscribes to every state item,
//! registers display, thermal and category providers named `test` at test priority (they report
//! nothing until told to), adds three fake power supplies through `coord_soft.c` and calls every
//! function of the C headers once through `coord_c.c`. It has a hint source of its own for each
//! hint, which claims only when told to.
//!
//! `/proc/lunar_coord_test` takes one command per write:
//!
//! - `display on|doze|off|unknown`: report through the `test` display provider;
//! - `provider del|add`: remove or re-add the `test` display provider;
//! - `low add|del|doze`: a second display provider, `test_low`, at generic priority;
//! - `fill thermal|category|del`: add generic providers named `fill` to the item until it holds
//!   four, or remove them;
//! - `thermal <level>|unknown`: report through the `test` thermal provider;
//! - `category unknown|game|video|camera|navigation|other`: report through the `test` category
//!   provider;
//! - `usb 0|1`, `wls 0|1|gone|back`, `bat charging|discharging|full`: the fake supplies;
//! - `seed <tid> <group>`: run the task_newtask write path on a thread with that group;
//! - `advance <ms>`: move the clock of core/ctx forward;
//! - `pid <tid>`: the thread whose context reads report;
//! - `claim|release scene|keytask|game`: take or drop the claim of the fixture's hint source;
//! - `hint <tid> scene|keytask|game on|off`: set a hint through the fixture's source.
//!
//! Reads give one `name value` per line: per state item the number of notifications and the last
//! value, the get_property calls that core/state made on the fake supplies, the C subscriber's
//! events, the visible processes through `ctx::visible()`, and the context of the selected thread.

#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::core::ctx;
use lunar::core::state::{
    self,
    Category,
    Display,
    Priority,
    Provider,
    Registration,
    Thermal,
    Topic, //
};
use lunar::core::stats;
use lunar::prelude::*;
use lunar::procfs::{
    self,
    ProcFile,
    Root, //
};
use lunar::sync::StaticMutex;

lunar::module! {
    type: CoordTest,
    name: "lunar_coord_test",
    authors: ["LunarKernel Developers"],
    description: "Read-only layer test of the lunar core, built in",
    license: "GPL",
}

mod ffi {
    //! The C halves of this object.

    #![expect(
        unsafe_code,
        reason = "the only unsafe code of the fixture: calls into its own C halves"
    )]

    use lunar::error::{
        Error,
        Result, //
    };

    extern "C" {
        fn lunar_coord_soft_add() -> i32;
        fn lunar_coord_soft_usb(online: i32);
        fn lunar_coord_soft_wls(cmd: i32) -> i32;
        fn lunar_coord_soft_bat(status: i32);
        fn lunar_coord_soft_queries() -> u64;
        fn lunar_coord_c_init() -> i32;
        fn lunar_coord_c_events() -> u64;
        fn lunar_coord_c_seed(tid: i32, group: u32) -> i32;
        fn lunar_coord_c_advance(ms: u32);
    }

    fn result(ret: i32) -> Result {
        if ret < 0 {
            Err(Error::from_errno(ret))
        } else {
            Ok(())
        }
    }

    pub(super) fn soft_add() -> Result {
        // SAFETY: an FFI call of this object's C half with no requirements.
        result(unsafe { lunar_coord_soft_add() })
    }

    pub(super) fn soft_usb(online: i32) {
        // SAFETY: as above.
        unsafe { lunar_coord_soft_usb(online) }
    }

    pub(super) fn soft_wls(cmd: i32) -> Result {
        // SAFETY: as above.
        result(unsafe { lunar_coord_soft_wls(cmd) })
    }

    pub(super) fn soft_bat(status: i32) {
        // SAFETY: as above.
        unsafe { lunar_coord_soft_bat(status) }
    }

    pub(super) fn soft_queries() -> u64 {
        // SAFETY: as above.
        unsafe { lunar_coord_soft_queries() }
    }

    pub(super) fn c_init() -> Result {
        // SAFETY: as above.
        result(unsafe { lunar_coord_c_init() })
    }

    pub(super) fn c_events() -> u64 {
        // SAFETY: as above.
        unsafe { lunar_coord_c_events() }
    }

    pub(super) fn c_seed(tid: i32, group: u32) -> Result {
        // SAFETY: as above.
        result(unsafe { lunar_coord_c_seed(tid, group) })
    }

    pub(super) fn c_advance(ms: u32) {
        // SAFETY: as above.
        unsafe { lunar_coord_c_advance(ms) }
    }
}

/// `POWER_SUPPLY_STATUS_*`.
const STATUS_CHARGING: i32 = 1;
const STATUS_DISCHARGING: i32 = 2;
const STATUS_FULL: i32 = 4;

lunar::core::stats::counters!(static COUNTERS: 3);

static COUNTER_NAMES: [&CStr; 3] = [
    c_str!("commands"),
    c_str!("command_errors"),
    c_str!("notifications"),
];

const TOPICS: [(Topic, &str); 5] = [
    (Topic::Display, "display"),
    (Topic::Charging, "charging"),
    (Topic::Thermal, "thermal"),
    (Topic::TopApp, "top_app"),
    (Topic::Category, "category"),
];

static SEEN: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static LAST: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Counts the notifications of one topic and keeps the last value.
struct Watch(usize);

impl state::Observer for Watch {
    fn changed(&self, event: &state::Event) {
        LAST[self.0].store(event.value, Ordering::Relaxed);
        SEEN[self.0].fetch_add(1, Ordering::Relaxed);
        COUNTERS.inc(2);
    }
}

static SCENE_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::Scene);
static KEYTASK_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::KeyTask);
static GAME_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::Game);

/// The providers, the hint claims and the selected thread; changed only by commands.
struct Control {
    display: Option<Provider>,
    thermal: Option<Provider>,
    category: Option<Provider>,
    low: Option<Provider>,
    scene: Option<ctx::HintClaim>,
    keytask: Option<ctx::HintClaim>,
    game: Option<ctx::HintClaim>,
    /// Generic providers named `fill` that `fill <topic>` adds until the topic is full.
    fill: [Option<Provider>; 4],
    pid: i32,
}

static CONTROL: StaticMutex<Control> = StaticMutex::new(Control {
    display: None,
    thermal: None,
    category: None,
    low: None,
    scene: None,
    keytask: None,
    game: None,
    fill: [const { None }; 4],
    pid: 1,
});

fn test_provider(topic: Topic) -> Result<Provider> {
    Provider::register(topic, Priority::Test, c_str!("test"))
}

fn group_of(name: &str) -> Option<u32> {
    Some(match name {
        "unknown" => 0,
        "top-app" | "top_app" => 1,
        "foreground" => 2,
        "background" => 3,
        "system-background" | "system_background" => 4,
        "restricted" => 5,
        "other" => 6,
        "foreground_window" => 7,
        _ => return None,
    })
}

fn group_name(group: ctx::Group) -> &'static str {
    match group {
        ctx::Group::Unknown => "unknown",
        ctx::Group::TopApp => "top_app",
        ctx::Group::Foreground => "foreground",
        ctx::Group::Background => "background",
        ctx::Group::SystemBackground => "system_background",
        ctx::Group::Restricted => "restricted",
        ctx::Group::Other => "other",
        ctx::Group::ForegroundWindow => "foreground_window",
        _ => "new",
    }
}

fn tier_name(tier: ctx::Tier) -> &'static str {
    match tier {
        ctx::Tier::Critical => "critical",
        ctx::Tier::Foreground => "foreground",
        ctx::Tier::Recent => "recent",
        ctx::Tier::Background => "background",
        ctx::Tier::Frozen => "frozen",
        ctx::Tier::System => "system",
    }
}

fn hint_of(name: &str) -> Result<(ctx::Hint, &'static ctx::HintSource)> {
    match name {
        "scene" => Ok((ctx::Hint::Scene, &SCENE_HINT)),
        "keytask" => Ok((ctx::Hint::KeyTask, &KEYTASK_HINT)),
        "game" => Ok((ctx::Hint::Game, &GAME_HINT)),
        _ => Err(EINVAL),
    }
}

fn claim_slot(control: &mut Control, hint: ctx::Hint) -> &mut Option<ctx::HintClaim> {
    match hint {
        ctx::Hint::KeyTask => &mut control.keytask,
        ctx::Hint::Game => &mut control.game,
        _ => &mut control.scene,
    }
}

fn command(line: &str) -> Result {
    let mut words = line.split_whitespace();
    let (cmd, arg, arg2, arg3) = (words.next(), words.next(), words.next(), words.next());
    let mut control = CONTROL.lock()?;
    match (cmd, arg) {
        (Some("display"), Some(value)) => {
            let value = match value {
                "on" => Display::On,
                "doze" => Display::Doze,
                "off" => Display::Off,
                "unknown" => Display::Unknown,
                _ => return Err(EINVAL),
            };
            control
                .display
                .as_ref()
                .ok_or(ENOENT)?
                .report_display(value)
        }
        (Some("provider"), Some("del")) => {
            control.display = None;
            Ok(())
        }
        (Some("provider"), Some("add")) => {
            control.display = None;
            control.display = Some(test_provider(Topic::Display)?);
            Ok(())
        }
        (Some("low"), Some("add")) => {
            control.low = None;
            control.low = Some(Provider::register(
                Topic::Display,
                Priority::Generic,
                c_str!("test_low"),
            )?);
            Ok(())
        }
        (Some("low"), Some("del")) => {
            control.low = None;
            Ok(())
        }
        (Some("fill"), Some("del")) => {
            control.fill = [const { None }; 4];
            Ok(())
        }
        (Some("fill"), Some(topic)) => {
            let topic = match topic {
                "thermal" => Topic::Thermal,
                "category" => Topic::Category,
                _ => return Err(EINVAL),
            };
            control.fill = [const { None }; 4];
            for slot in control.fill.iter_mut() {
                match Provider::register(topic, Priority::Generic, c_str!("fill")) {
                    Ok(provider) => *slot = Some(provider),
                    Err(e) if e == ENOSPC => break,
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        }
        (Some("low"), Some("doze")) => control
            .low
            .as_ref()
            .ok_or(ENOENT)?
            .report_display(Display::Doze),
        (Some("thermal"), Some(value)) => {
            let value = match value {
                "unknown" => Thermal::Unknown,
                level => Thermal::Level(level.parse::<u32>().map_err(|_| EINVAL)?),
            };
            control
                .thermal
                .as_ref()
                .ok_or(ENOENT)?
                .report_thermal(value)
        }
        (Some("category"), Some(value)) => {
            let value = match value {
                "unknown" => Category::Unknown,
                "game" => Category::Game,
                "video" => Category::Video,
                "camera" => Category::Camera,
                "navigation" => Category::Navigation,
                "other" => Category::Other,
                _ => return Err(EINVAL),
            };
            control
                .category
                .as_ref()
                .ok_or(ENOENT)?
                .report_category(value)
        }
        (Some("claim"), Some(name)) => {
            let (hint, source) = hint_of(name)?;
            let claim = source.claim()?;
            *claim_slot(&mut control, hint) = Some(claim);
            Ok(())
        }
        (Some("release"), Some(name)) => {
            let (hint, _) = hint_of(name)?;
            drop(claim_slot(&mut control, hint).take().ok_or(ENOENT)?);
            Ok(())
        }
        (Some("hint"), Some(tid)) => {
            let tid = tid.parse::<i32>().map_err(|_| EINVAL)?;
            let (_, source) = hint_of(arg2.ok_or(EINVAL)?)?;
            let on = match arg3 {
                Some("on") => true,
                Some("off") => false,
                _ => return Err(EINVAL),
            };
            let task = lunar::task::get_by_vpid(tid).ok_or(ESRCH)?;
            source.set(lunar::task::Task::from_kernel(&task), on);
            Ok(())
        }
        (Some("usb"), Some("0")) => {
            ffi::soft_usb(0);
            Ok(())
        }
        (Some("usb"), Some("1")) => {
            ffi::soft_usb(1);
            Ok(())
        }
        (Some("wls"), Some(value)) => ffi::soft_wls(match value {
            "0" => 0,
            "1" => 1,
            "gone" => 2,
            "back" => 3,
            _ => return Err(EINVAL),
        }),
        (Some("bat"), Some(value)) => {
            ffi::soft_bat(match value {
                "charging" => STATUS_CHARGING,
                "discharging" => STATUS_DISCHARGING,
                "full" => STATUS_FULL,
                _ => return Err(EINVAL),
            });
            Ok(())
        }
        (Some("seed"), Some(tid)) => {
            let tid = tid.parse::<i32>().map_err(|_| EINVAL)?;
            let group = arg2.and_then(group_of).ok_or(EINVAL)?;
            ffi::c_seed(tid, group)
        }
        (Some("advance"), Some(ms)) => {
            ffi::c_advance(ms.parse::<u32>().map_err(|_| EINVAL)?);
            Ok(())
        }
        (Some("pid"), Some(tid)) => {
            control.pid = tid.parse::<i32>().map_err(|_| EINVAL)?;
            Ok(())
        }
        _ => Err(EINVAL),
    }
}

struct Ctl;

static CTL: Ctl = Ctl;

impl ProcFile for Ctl {
    const WRITE_MAX: usize = 64;

    fn write(&self, data: &[u8]) -> Result<usize> {
        COUNTERS.inc(0);
        let line = core::str::from_utf8(data).map_err(|_| EINVAL)?;
        command(line.trim()).inspect_err(|_| COUNTERS.inc(1))?;
        Ok(data.len())
    }

    fn show(&self, seq: &procfs::SeqFile) -> Result {
        for (i, (_, name)) in TOPICS.iter().enumerate() {
            let seen = SEEN[i].load(Ordering::Relaxed);
            let last = LAST[i].load(Ordering::Relaxed);
            procfs::seq_print!(seq, "sub_{}_count {}\n", name, seen);
            procfs::seq_print!(seq, "sub_{}_last {}\n", name, last);
        }
        procfs::seq_print!(seq, "supply_get_property {}\n", ffi::soft_queries());
        procfs::seq_print!(seq, "c_category_events {}\n", ffi::c_events());

        let visible = ctx::visible();
        procfs::seq_print!(seq, "visible_count {}\n", visible.len());
        if let Some(v) = visible.iter().last() {
            procfs::seq_print!(
                seq,
                "visible_last {}:{}:{}:{}\n",
                v.tgid,
                v.uid,
                u32::from(v.top) | u32::from(v.window) << 1,
                v.display.map_or(-1, i32::from)
            );
        }

        let pid = CONTROL.lock()?.pid;
        procfs::seq_print!(seq, "pid {}\n", pid);
        let Some(task) = lunar::task::get_by_vpid(pid) else {
            procfs::seq_print!(seq, "task none\n");
            return Ok(());
        };
        let task = lunar::task::Task::from_kernel(&task);
        let of = ctx::of(task);
        let proc = ctx::proc(task);
        procfs::seq_print!(seq, "group {}\n", group_name(of.group()));
        procfs::seq_print!(seq, "render {}\n", u32::from(of.render()));
        let hints = u32::from(of.hint(ctx::Hint::Scene))
            | u32::from(of.hint(ctx::Hint::KeyTask)) << 1
            | u32::from(of.hint(ctx::Hint::Game)) << 2;
        procfs::seq_print!(seq, "hints {}\n", hints);
        procfs::seq_print!(seq, "frozen {}\n", u32::from(proc.frozen()));
        procfs::seq_print!(seq, "tier {}\n", tier_name(of.tier()));
        procfs::seq_print!(seq, "proc_group {}\n", group_name(proc.group()));
        procfs::seq_print!(seq, "top_enter_ms {}\n", proc.top_enter_ms().unwrap_or(0));
        procfs::seq_print!(seq, "top_leave_ms {}\n", proc.top_leave_ms().unwrap_or(0));
        procfs::seq_print!(seq, "frozen_ms {}\n", proc.frozen_since_ms().unwrap_or(0));
        procfs::seq_print!(seq, "now_ms {}\n", ctx::now_ms());
        Ok(())
    }
}

struct CoordTest {
    _proc: Root,
    _subs: KVec<Registration<Watch>>,
    _file: stats::File<3>,
    _dir: stats::Dir,
}

impl Module for CoordTest {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        CONTROL.init(c_str!("lunar_coord_test"))?;
        let dir = stats::Dir::get(c_str!("test"), c_str!("coord"))?;
        let file = stats::File::add(&dir, &COUNTER_NAMES, &COUNTERS)?;

        let mut subs = KVec::with_capacity(TOPICS.len(), GFP_KERNEL)?;
        for (i, (topic, _)) in TOPICS.iter().enumerate() {
            subs.push(state::subscribe(*topic, Watch(i))?, GFP_KERNEL)?;
        }

        {
            let mut control = CONTROL.lock()?;
            control.display = Some(test_provider(Topic::Display)?);
            control.thermal = Some(test_provider(Topic::Thermal)?);
            control.category = Some(test_provider(Topic::Category)?);
        }

        ffi::soft_add()?;
        ffi::c_init()?;

        let mut proc = Root::new();
        proc.add_file(c_str!("lunar_coord_test"), 0o600, &CTL)?;
        pr_info!("ready\n");
        Ok(CoordTest {
            _proc: proc,
            _subs: subs,
            _file: file,
            _dir: dir,
        })
    }
}

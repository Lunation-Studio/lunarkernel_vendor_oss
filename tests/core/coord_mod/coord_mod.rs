// SPDX-License-Identifier: GPL-2.0

//! Loadable-module test of the facade of the lunar core.
//!
//! At load time it publishes `/sys/kernel/lunar/test/coord_mod/stats`, times one section,
//! subscribes to the category item, registers a category provider named `coord_mod` at SoC
//! priority that reports `game`, reads the context of the loading task, claims the scene hint
//! and sets it on the loading task. It also reports a VIP boost of the loading task and a game
//! floor to core/boost, reads the kinds back and ends both before init returns; kinds that do not
//! match fail the load. Unloading drops all of them, so the category falls back to what other
//! providers report, the scene hint is off on every thread and no task holds the VIP kind.
//!
//! Every generic of the facade is instantiated here, in a module, and every hint and boost
//! function is called: if a body that a module compiles called a C function that the kernel does
//! not export, the module would not link.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::core::boost;
use lunar::core::ctx;
use lunar::core::state::{
    self,
    Category,
    Priority,
    Provider,
    Registration,
    Topic, //
};
use lunar::core::stats;
use lunar::prelude::*;

lunar::module! {
    type: CoordMod,
    name: "lunar_coord_mod",
    authors: ["LunarKernel Developers"],
    description: "Read-only layer test of the lunar core, module",
    license: "GPL",
}

lunar::core::stats::counters!(static COUNTERS: 3);

static COUNTER_NAMES: [&CStr; 3] = [
    c_str!("notifications"),
    c_str!("load_ns"),
    c_str!("load_timed"),
];

static SEEN: AtomicU64 = AtomicU64::new(0);

static SCENE_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::Scene);

/// Counts the category notifications.
struct Watch;

impl state::Observer for Watch {
    fn changed(&self, event: &state::Event) {
        SEEN.fetch_add(1, Ordering::Relaxed);
        COUNTERS.inc(0);
        pr_debug!("category {}\n", event.value);
    }
}

struct CoordMod {
    _hint: ctx::HintClaim,
    _provider: Provider,
    _sub: Registration<Watch>,
    _file: stats::File<3>,
    _dir: stats::Dir,
}

impl Module for CoordMod {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let timed = stats::Timed::start(&COUNTERS, 1);
        let dir = stats::Dir::get(c_str!("test"), c_str!("coord_mod"))?;
        let file = stats::File::add(&dir, &COUNTER_NAMES, &COUNTERS)?;
        let sub = state::subscribe(Topic::Category, Watch)?;
        let provider = Provider::register(Topic::Category, Priority::Soc, c_str!("coord_mod"))?;
        provider.report_category(Category::Game)?;

        let hint = SCENE_HINT.claim()?;
        let current = lunar::task::current();
        SCENE_HINT.set(&current, true);
        let of = ctx::of(&current);
        let proc = ctx::proc(&current);
        pr_info!(
            "loaded: tier {:?} group {:?} proc_group {:?} frozen {} scene {}\n",
            of.tier(),
            of.group(),
            proc.group(),
            proc.frozen(),
            of.hint(ctx::Hint::Scene)
        );
        check_boost(&current)?;
        drop(timed);
        Ok(CoordMod {
            _hint: hint,
            _provider: provider,
            _sub: sub,
            _file: file,
            _dir: dir,
        })
    }
}

/// Grants and revokes a VIP boost of `task` and the game floor, and checks the kinds in between.
///
/// Kinds that do not match fail the load, so the module section of the QEMU client fails.
fn check_boost(task: &lunar::task::Task) -> Result {
    boost::grant(task, boost::Kind::Vip, 7);
    let held = boost::kinds(task);
    boost::grant_global(boost::Global::GameFloor, 1);
    boost::revoke_global(boost::Global::GameFloor);
    boost::revoke(task, boost::Kind::Vip);
    let after = boost::kinds(task);
    if !held.contains(boost::Kind::Vip) || held.is_empty() || after.contains(boost::Kind::Vip) {
        pr_err!("boost: vip held {:?}, then {:?}\n", held, after);
        boost::clear_all(boost::Kind::Vip);
        return Err(EINVAL);
    }
    pr_info!("boost: vip granted and revoked\n");
    Ok(())
}

impl Drop for CoordMod {
    fn drop(&mut self) {
        boost::clear_all(boost::Kind::Vip);
        pr_info!(
            "unloaded: {} notifications, {} counted\n",
            SEEN.load(Ordering::Relaxed),
            COUNTERS.sum(0)
        );
    }
}

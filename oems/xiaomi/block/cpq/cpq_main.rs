// SPDX-License-Identifier: GPL-2.0
//! Popsicle CPQ: the behaviour of the OS4.0.0.44 cpq elevator.
//! With core/ctx, bg_source selects the background check and exposes statistics.
#![deny(unsafe_code)]
#![warn(clippy::undocumented_unsafe_blocks)]

mod ffi;

use lunar::ffi::c_void;
use lunar::{
    block,
    prelude::*, //
};

/// The `bg_source` switch of the background cpuset check: 0 stock, 1 the core/ctx group (stock
/// when unknown), 2 stock while counting where core/ctx disagrees; counters in `stats`.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
mod bg {
    use lunar::core::{
        ctx,
        stats, //
    };
    use lunar::prelude::*;
    use lunar::sysctl::{
        Bound,
        Entry,
        Registration,
        Table,
        Value, //
    };

    const BG_SOURCE_DEFAULT: u32 = 2;
    static MAX: u32 = 2;
    static SOURCE: Value<u32> = Value::new(BG_SOURCE_DEFAULT);

    static TABLE: Table<1> = Table::new([Entry::uint(
        c_str!("bg_source"),
        &SOURCE,
        0o644,
        Bound::Zero,
        Bound::Value(&MAX),
    )]);

    stats::counters!(static COUNTERS: 5);

    static NAMES: [&CStr; 5] = [
        c_str!("bg_calls"),
        c_str!("bg_core"),
        c_str!("bg_unknown"),
        c_str!("bg_stock_only"),
        c_str!("bg_core_only"),
    ];

    const CALLS: usize = 0;
    const CORE: usize = 1;
    const UNKNOWN: usize = 2;
    const STOCK_ONLY: usize = 3;
    const CORE_ONLY: usize = 4;

    pub(crate) struct Nodes {
        _sysctl: Option<Registration<1>>,
        _stats: Option<stats::File<5>>,
    }

    pub(crate) fn register() -> Nodes {
        let sysctl = TABLE
            .register_lunar(c_str!("block"), c_str!("cpq"))
            .map_err(|e| pr_warn!("bg_source sysctl registration failed: {}\n", e.to_errno()))
            .ok();
        let stats = stats::Dir::get(c_str!("block"), c_str!("cpq"))
            .and_then(|dir| stats::File::add(&dir, &NAMES, &COUNTERS))
            .map_err(|e| pr_warn!("background stats registration failed: {}\n", e.to_errno()))
            .ok();
        Nodes {
            _sysctl: sysctl,
            _stats: stats,
        }
    }

    /// The answer of the background check under the current `bg_source`; `stock` is the stock check.
    pub(crate) fn background(stock: impl FnOnce() -> bool) -> bool {
        let source = SOURCE.get();
        if source != 1 && source != 2 {
            return stock();
        }
        COUNTERS.inc(CALLS);
        let group = ctx::of(&lunar::task::current()).group();
        if source == 1 {
            if group == ctx::Group::Unknown {
                COUNTERS.inc(UNKNOWN);
                return stock();
            }
            COUNTERS.inc(CORE);
            return group == ctx::Group::Background;
        }
        let result = stock();
        if group == ctx::Group::Unknown {
            COUNTERS.inc(UNKNOWN);
        } else if (group == ctx::Group::Background) != result {
            COUNTERS.inc(if result { STOCK_ONLY } else { CORE_ONLY });
        }
        result
    }
}

lunar::module! {
    type: Cpq,
    name: "cpq",
    authors: ["LunarKernel Developers"],
    description: "CPQ IO scheduler",
    license: "GPL",
    alias: ["cpq-iosched"],
}

type Handle = *mut c_void;
const LEVELS: usize = 5;
const DEFAULT: u32 = 5;

fn name_level(name: &kernel::str::CStr) -> u32 {
    match name.as_bytes() {
        b"vip" => 0,
        b"hipri" => 1,
        b"lowpri" => 3,
        b"limit" => 4,
        _ => DEFAULT,
    }
}

struct Cpq {
    elevator: Option<block::Registration<ffi::Ops>>,
    policy: Option<block::blkcg::Registration>,
    extension: Option<ffi::Extension>,
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    _bg: bg::Nodes,
}

impl kernel::Module for Cpq {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let extension = ffi::Extension::start()?;
        let mut cpq = Self {
            elevator: None,
            policy: None,
            extension: Some(extension),
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            _bg: bg::register(),
        };
        cpq.policy = Some(ffi::register_policy()?);
        cpq.elevator = Some(ffi::register_elevator(module)?);
        Ok(cpq)
    }
}

impl Drop for Cpq {
    fn drop(&mut self) {
        drop(self.elevator.take());
        drop(self.policy.take());
        drop(self.extension.take());
    }
}

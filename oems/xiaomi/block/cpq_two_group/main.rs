// SPDX-License-Identifier: GPL-2.0-only
//! Xiaomi two-group Command Priority Queueing elevator.
//! With core/ctx, bg_source selects the background check and exposes statistics.

#![deny(unsafe_code)]

use lunar::prelude::*;

mod ffi;
mod queue;
mod settings;

/// The `bg_source` switch of the background cpuset check: 0 stock, 1 the core/ctx group (stock
/// when unknown), 2 stock while counting where core/ctx disagrees; counters in `stats`.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
mod bg {
    use lunar::prelude::*;
    use lunar::sysctl::Registration;
    use lunar_core::{
        ctx,
        stats, //
    };

    const BG_SOURCE_DEFAULT: u32 = 2;
    static MAX: u32 = 2;

    lunar::sysctl! {
        TABLE {
            path: (c"block", c"cpq"),
            bg_source: u32 {
                default: BG_SOURCE_DEFAULT,
                min: zero,
                max: &MAX,
            },
        },
    }

    lunar_core::counters! {
        COUNTERS {
            bg_calls,
            bg_core,
            bg_unknown,
            bg_stock_only,
            bg_core_only,
        },
    }

    pub(crate) struct Nodes {
        _sysctl: Option<Registration<1>>,
        _stats: Option<stats::File<5>>,
    }

    pub(crate) fn register() -> Nodes {
        let sysctl = TABLE
            .register()
            .map_err(|e| {
                pr_warn!(
                    "cpq: bg_source sysctl registration failed: {}\n",
                    e.to_errno()
                )
            })
            .ok();
        let stats = stats::Dir::get(c"block", c"cpq")
            .and_then(|dir| stats::File::add(&dir, &COUNTERS))
            .map_err(|e| {
                pr_warn!(
                    "cpq: background stats registration failed: {}\n",
                    e.to_errno()
                )
            })
            .ok();
        Nodes {
            _sysctl: sysctl,
            _stats: stats,
        }
    }

    /// The answer of the background check under the current `bg_source`; `stock` is the stock check.
    pub(crate) fn background(stock: impl FnOnce() -> bool) -> bool {
        let source = TABLE.bg_source.get();
        if source != 1 && source != 2 {
            return stock();
        }
        COUNTERS.bg_calls.inc();
        let group = ctx::of(&lunar::task::current()).group();
        if source == 1 {
            if group == ctx::Group::Unknown {
                COUNTERS.bg_unknown.inc();
                return stock();
            }
            COUNTERS.bg_core.inc();
            return group == ctx::Group::Background;
        }
        let result = stock();
        if group == ctx::Group::Unknown {
            COUNTERS.bg_unknown.inc();
        } else if (group == ctx::Group::Background) != result {
            if result {
                COUNTERS.bg_stock_only.inc();
            } else {
                COUNTERS.bg_core_only.inc();
            }
        }
        result
    }
}

lunar::module! {
    type: Cpq,
    name: "cpq",
    description: "COQ IO scheduler",
    log_prefix: none,
    alias: ["cpq-iosched"],
}

struct Cpq {
    _registration: lunar::block::Registration<ffi::Ops>,
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    _bg: bg::Nodes,
}

impl Module for Cpq {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _registration: ffi::register(module)?,
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            _bg: bg::register(),
        })
    }
}

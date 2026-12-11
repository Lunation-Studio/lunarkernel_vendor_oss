// SPDX-License-Identifier: GPL-2.0
//! Xiaomi SFI tag limit: whether the current task is in a cpuset whose name starts with
//! "background", as the Xiaomi stock 6.12 kernel checks it.
//!
//! `blk_mq_get_tag()` calls the check as `lunar_sfi_background_task()` (block/blk-mq-tag.c,
//! patches/android16-6.12/0001). It stays out of block/ because the cgroup types it needs would
//! change the CRCs of the symbols exported from blk-mq-tag.c. With core/ctx, bg_source selects
//! the check and exposes statistics.
#![forbid(unsafe_code)]

use lunar::cgroup::SubsysId;
use lunar::prelude::*;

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
            path: (c"block", c"sfi_tag_limit"),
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
            .map_err(|e| pr_warn!("bg_source sysctl registration failed: {}\n", e.to_errno()))
            .ok();
        let stats = stats::Dir::get(c"block", c"sfi_tag_limit")
            .and_then(|dir| stats::File::add(&dir, &COUNTERS))
            .map_err(|e| pr_warn!("background stats registration failed: {}\n", e.to_errno()))
            .ok();
        Nodes {
            _sysctl: sysctl,
            _stats: stats,
        }
    }

    /// The answer of the background check under the current `bg_source`; `stock` is the stock
    /// check.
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
    type: Sfi,
    name: "sfi",
    description: "Xiaomi SFI tag limit",
}

/// The stock check: the current task's cpuset name starts with "background".
fn stock_background() -> bool {
    // Top-level cpusets are answered by the lunar crate's lockless name cache. The root's empty
    // name and the stock "/" both fail the match.
    if let Some(matched) = lunar::cgroup::current_cpuset_name_matches(c"background", true) {
        return matched;
    }
    // kernfs frees a renamed node's old name without waiting for RCU, so `Css::name` copies it
    // under kernfs's rename lock. The cgroup and its node stay valid under the RCU read lock.
    let mut name = [0; 16];
    let rcu = lunar::sync::rcu::read_lock();
    let task = lunar::task::current();
    lunar::cgroup::task_css(&task, SubsysId::Cpuset, &rcu)
        .is_some_and(|css| css.name(&mut name).to_bytes().starts_with(b"background"))
}

/// `bool lunar_sfi_background_task(void)`: the stock check, or what `bg_source` selects.
#[lunar::c_fn(lunar_sfi_background_task)]
fn lunar_sfi_background_task_rust() -> bool {
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    {
        bg::background(stock_background)
    }
    #[cfg(not(CONFIG_LUNAR_CORE_CTX))]
    {
        stock_background()
    }
}

struct Sfi {
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    _bg: bg::Nodes,
}

impl lunar::Module for Sfi {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            _bg: bg::register(),
        })
    }
}

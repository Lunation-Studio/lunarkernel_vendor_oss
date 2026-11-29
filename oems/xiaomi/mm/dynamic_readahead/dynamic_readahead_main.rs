// SPDX-License-Identifier: GPL-2.0

#![forbid(unsafe_code)]

//! dynamic_readahead: the Xiaomi popsicle stock module of the same name, rewritten in Rust.
//!
//! The behaviour follows the module in popsicle OS4.0.0.44. Four Android vendor hooks:
//!
//! - `android_vh_ra_tuning_max_page`: for a non-RT task of the `background` cpuset while free
//!   pages are below the high watermark sum taken at init, cap the readahead window at half of
//!   `ra_pages`.
//! - `android_vh_tune_mmap_readaround`: same condition; mmap readaround starts a quarter window
//!   before the fault, is half a window long and has an eighth of a window of async readahead.
//! - `android_vh_page_cache_ra_order_bypass`: on ext4, f2fs and erofs, readahead takes no large
//!   folios (order 0, bypass).
//! - `android_vh_should_fault_around`: no fault-around for system UIDs (below 10000) and for apps
//!   whose app id user space put on the `fault_around` list.
//!
//! Native lunar declarations provide hook probes and module parameters with the stock names,
//! types and modes. Shared lunar accessors provide readahead, task, cgroup and VM operations.
//! With core/ctx, bg_source selects the background check and exposes statistics.

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use kernel::{
    c_str,
    error::code::ENOSPC,
    str::CStr, //
};
use lunar::cgroup::{
    self,
    SubsysId, //
};
use lunar::ffi::{
    c_int,
    c_uint,
    c_ulong, //
};
use lunar::mm::stat::{
    self,
    ZoneStatItem, //
};
use lunar::module_param::ParamCb;
use lunar::parse;
use lunar::prelude::*;
use lunar::sysfs::SysfsBuf;
use lunar::task::{
    self,
    CurrentExt, //
};
use lunar::vendor_hook::Registration;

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
            .register_lunar(c_str!("vm"), c_str!("dynamic_readahead"))
            .map_err(|e| pr_warn!("bg_source sysctl registration failed: {}\n", e.to_errno()))
            .ok();
        let stats = stats::Dir::get(c_str!("vm"), c_str!("dynamic_readahead"))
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
    type: DynamicReadahead,
    name: "dynamic_readahead",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi dynamic readahead (background readahead caps, large folio bypass, per-app fault-around), in Rust",
    license: "GPL",
}

lunar::declare_params! {
    param {
        static ENABLE: bool = true, name: enable, perm: 0o600,
        description: "dynamic_readahead.enable=1 to indicate supporting dynamic readahead or not ";
    }
    param {
        static LARGE_FOLIO_OFF: bool = true, name: ra_close_large_folio_enable, perm: 0o600,
        description: "ra_close_large_folio_enable = 1 to indicate supporting ra_close_large_folio";
    }
    callback {
        fault_around: FaultAround, name: fault_around, perm: 0o660,
        description: "write uid to disable fault_around for that app, write 0 to clear all, tracked appid range: [0,512)";
    }
}

/// First UID of an app (`AID_APP_START`).
const APP_UID_START: u32 = 10000;
/// The stock module takes the app id as `uid % 10000`, not `uid % 100000` (the per-user range):
/// user 1's UID 110005 counts as app id 5, like user 0's 10005. Kept as is.
const APP_ID_DIV: u32 = 10000;
/// Tracked app ids: `[0, 512)`.
const FAULT_AROUND_IDS: u32 = 512;

/// Filesystems whose readahead takes no large folios: ext4, f2fs, erofs.
const LARGE_FOLIO_OFF_MAGIC: [c_ulong; 3] = [0xef53, 0xf2f5_2010, 0xe0f5_e1e2];

/// App ids whose fault-around is off; bit n is app id n.
static FAULT_AROUND_OFF: [AtomicU64; (FAULT_AROUND_IDS / 64) as usize] =
    [const { AtomicU64::new(0) }; (FAULT_AROUND_IDS / 64) as usize];

/// Hook data: the high watermark sum of all zones, taken once at init like the stock module.
struct State {
    high_wm: AtomicU64,
}

static STATE: State = State {
    high_wm: AtomicU64::new(0),
};

/// The condition of both readahead caps: enabled, current task in the `background` cpuset, not
/// a realtime or deadline task (`prio >= 100`), and free pages below the high watermark sum.
///
/// The stock module checks the cpuset name second; it is checked last here because it is the
/// costliest check: lunar answers top-level cpusets from a lockless cache and copies other names
/// under `kernfs_rename_lock`. The other conditions have no side effects, so the result is the
/// same. With core/ctx, `bg_source` may answer the cpuset check from the core context or count
/// where the two disagree; its counters see only the checks that get past the other conditions.
fn background_low_memory(state: &State) -> bool {
    if !ENABLE.get() {
        return false;
    }
    if (task::current().prio() as u32) < 100 {
        return false;
    }
    if (stat::global_zone_page_state(ZoneStatItem::FreePages) as u64)
        >= state.high_wm.load(Ordering::Relaxed)
    {
        return false;
    }
    background()
}

fn stock_background() -> bool {
    cgroup::current_css_name_eq(SubsysId::Cpuset, c_str!("background"))
}

/// Whether the current task counts as background: the stock check, or what `bg_source` selects.
fn background() -> bool {
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    {
        crate::bg::background(stock_background)
    }
    #[cfg(not(CONFIG_LUNAR_CORE_CTX))]
    {
        stock_background()
    }
}

/// `max_pages = min(max_pages, ra_pages / 2)`, compared as signed 64-bit values like the stock
/// module (a `max_pages` above `i64::MAX` is kept).
fn capped_max_pages(old: c_ulong, ra_pages: c_uint) -> c_ulong {
    let cap = (ra_pages >> 1) as c_ulong;
    if (old as i64) < (cap as i64) {
        old
    } else {
        cap
    }
}

/// The mmap readaround window `(start, size, async_size)` for a fault at `pgoff`.
fn readaround_window(ra_pages: c_uint, pgoff: c_ulong) -> (c_ulong, c_uint, c_uint) {
    // 64-bit wrapping subtraction, then a negative result (as i64) becomes 0, like the stock
    // module.
    let start = pgoff.wrapping_sub((ra_pages >> 2) as c_ulong);
    let start = if (start as i64) < 0 { 0 } else { start };
    (start, ra_pages >> 1, ra_pages >> 3)
}

/// Whether a task with `uid` faults around.
fn fault_around(uid: u32) -> bool {
    if uid < APP_UID_START {
        return false;
    }
    let id = uid % APP_ID_DIV;
    if id >= FAULT_AROUND_IDS {
        return true;
    }
    let word = FAULT_AROUND_OFF[(id / 64) as usize].load(Ordering::Relaxed);
    word & (1u64 << (id % 64)) == 0
}

lunar::vendor_hook! {
    /// `android_vh_ra_tuning_max_page(struct readahead_control *ractl, unsigned long *max_page)`.
    struct RaTuningMaxPage: android_vh_ra_tuning_max_page(
        state: &State,
        ractl,
        max_page,
    ) => on_ra_tuning_max_page;
}

fn on_ra_tuning_max_page(
    state: &State,
    ractl: &lunar::mm::ReadaheadControl,
    max_page: &mut lunar::ffi::c_ulong,
) {
    if background_low_memory(state) {
        let ra_pages = ractl.ra_pages();
        *max_page = capped_max_pages(*max_page, ra_pages);
    }
}

lunar::vendor_hook! {
    /// `android_vh_tune_mmap_readaround(unsigned int ra_pages, pgoff_t pgoff, pgoff_t *start,
    /// unsigned int *size, unsigned int *async_size)`.
    struct TuneMmapReadaround: android_vh_tune_mmap_readaround(
        state: &State,
        ra_pages,
        pgoff,
        window,
    ) => on_tune_mmap_readaround;
}

fn on_tune_mmap_readaround(
    state: &State,
    ra_pages: lunar::ffi::c_uint,
    pgoff: lunar::ffi::c_ulong,
    window: lunar::mm::Readaround<'_>,
) {
    if background_low_memory(state) {
        let (s, n, a) = readaround_window(ra_pages, pgoff);
        window.store(s, n, a);
    }
}

lunar::vendor_hook! {
    /// `android_vh_page_cache_ra_order_bypass(struct readahead_control *ractl,
    /// struct file_ra_state *ra, int new_order, gfp_t *gfp, bool *bypass)`.
    struct RaOrderBypass: android_vh_page_cache_ra_order_bypass(
        _state: &State,
        ractl,
        ra,
        _new_order,
        _gfp,
        bypass,
    ) => on_ra_order_bypass;
}

fn on_ra_order_bypass(
    _state: &State,
    ractl: Option<&lunar::mm::ReadaheadControl>,
    ra: &lunar::mm::FileRaState,
    _new_order: lunar::ffi::c_int,
    _gfp: &mut lunar::bindings::gfp_t,
    bypass: &mut bool,
) {
    let Some(ractl) = ractl else {
        return;
    };
    if !LARGE_FOLIO_OFF.get() {
        return;
    }
    let Some(magic) = ractl.sb_magic() else {
        return;
    };
    if LARGE_FOLIO_OFF_MAGIC.contains(&magic) {
        ra.clear_order();
        *bypass = true;
    }
}

lunar::vendor_hook! {
    /// `android_vh_should_fault_around(struct vm_fault *vmf, bool *should_around)`.
    struct ShouldFaultAround: android_vh_should_fault_around(
        _state: &State,
        _vmf,
        should_around,
    ) => on_should_fault_around;
}

fn on_should_fault_around(
    _state: &State,
    _vmf: Option<&lunar::mm::VmFault>,
    should_around: &mut bool,
) {
    let uid = task::current_uid();
    *should_around = fault_around(uid);
}

/// `fault_around` parameter write, after `kstrtouint(val, 10, &uid)`:
/// 0 clears the list, an app UID adds its app id, anything else is an error.
fn fault_around_store(uid: u32) -> Result {
    if uid == 0 {
        for word in &FAULT_AROUND_OFF {
            word.store(0, Ordering::Relaxed);
        }
        return Ok(());
    }
    if uid < APP_UID_START {
        return Err(EINVAL);
    }
    let id = uid % APP_ID_DIV;
    if id >= FAULT_AROUND_IDS {
        return Err(ENOSPC);
    }
    FAULT_AROUND_OFF[(id / 64) as usize].fetch_or(1u64 << (id % 64), Ordering::Relaxed);
    Ok(())
}

/// The first listed app id at or after `from`, or -1.
fn fault_around_next(from: u32) -> c_int {
    let mut id = from;
    while id < FAULT_AROUND_IDS {
        let word = FAULT_AROUND_OFF[(id / 64) as usize].load(Ordering::Relaxed);
        let rest = word >> (id % 64);
        if rest != 0 {
            return (id + rest.trailing_zeros()) as c_int;
        }
        id = (id / 64 + 1) * 64;
    }
    -1
}

struct FaultAround;

impl ParamCb for FaultAround {
    fn set(value: &CStr) -> Result {
        let uid = parse::kstrtouint(value, 10)?;
        fault_around_store(uid)
    }

    fn get(buf: &mut SysfsBuf<'_>) -> Result<usize> {
        let mut id = fault_around_next(0);
        while id >= 0 {
            // At most 512 six-byte lines fit in a 4 KiB page. Decimal unsigned formatting and
            // the next-id sampling order are identical to the old scnprintf("%u\n") loop.
            buf.write_fmt(format_args!("{}\n", APP_UID_START + id as u32))?;
            id = fault_around_next(id as u32 + 1);
        }
        Ok(buf.len())
    }
}

/// Fields drop in declaration order, which is the stock module's unregister order: fault-around,
/// max pages, readaround, large folio bypass.
struct DynamicReadahead {
    _fault_around: Option<Registration<ShouldFaultAround>>,
    _max_page: Registration<RaTuningMaxPage>,
    _readaround: Registration<TuneMmapReadaround>,
    _ra_order_bypass: Registration<RaOrderBypass>,
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    _bg: bg::Nodes,
}

impl kernel::Module for DynamicReadahead {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        // The stock module registers the hooks first and then sums the watermarks; summing first
        // leaves out the short window in which the caps saw a high watermark of 0 (never apply).
        let high_wm = stat::high_wmark_sum(0);
        STATE.high_wm.store(high_wm, Ordering::Relaxed);

        // A failure of the first three unregisters what is already registered (drop order) and
        // fails the load, like the stock module; a failure of the fourth is only logged.
        let max_page = Registration::<RaTuningMaxPage>::new_static(&STATE).inspect_err(|e| {
            pr_err!(
                "register_trace_android_vh_ra_tuning_max_page failed! ret={}\n",
                e.to_errno()
            )
        })?;
        let readaround =
            Registration::<TuneMmapReadaround>::new_static(&STATE).inspect_err(|e| {
                pr_err!(
                    "register_trace_android_vh_tune_mmap_readaround failed! ret={}\n",
                    e.to_errno()
                )
            })?;
        let ra_order_bypass =
            Registration::<RaOrderBypass>::new_static(&STATE).inspect_err(|e| {
                pr_err!(
                    "register hook trace_android_vh_page_cache_ra_order_bypass failed! ret={}\n",
                    e.to_errno()
                )
            })?;
        let fault_around = match Registration::<ShouldFaultAround>::new_static(&STATE) {
            Ok(r) => Some(r),
            Err(e) => {
                pr_err!(
                    "register_trace_android_vh_should_fault_around failed: {}\n",
                    e.to_errno()
                );
                None
            }
        };

        pr_info!("dynamic_readahead_init high_wm: {}\n", high_wm);
        Ok(DynamicReadahead {
            _fault_around: fault_around,
            _max_page: max_page,
            _readaround: readaround,
            _ra_order_bypass: ra_order_bypass,
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            _bg: bg::register(),
        })
    }
}

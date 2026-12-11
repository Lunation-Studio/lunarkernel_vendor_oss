// SPDX-License-Identifier: GPL-2.0-only

//! Smart freq: each cluster runs at most at its no-reason frequency until a reason (boost,
//! sustained high utilization, many big tasks, a pipeline, thermal rotation and others) lifts
//! the cap, with a hysteresis per reason. On SoCs with AMU counters the IPC level of the
//! cluster's CPUs raises the internal frequency limit too.
#![deny(unsafe_code)]

use core::{
    ffi::CStr,
    fmt::Write, //
};
use lunar::{
    cpu::PossibleCpu,
    ffi::c_ulong,
    prelude::*,
    sync::StaticMutex,
    sysctl::Request, //
};

use crate::ffi::smart_freq::{
    self as platform,
    Cluster,
    Info,
    BIG_TASKCNT,
    BOOST,
    FREQ_CAPS,
    FREQ_MAX,
    IPC_A,
    IPC_B,
    IPC_LEVELS,
    IPC_PARTICIPATION,
    LEGACY_REASONS,
    LRPB,
    NO_REASON,
    PIPELINE_120FPS,
    PIPELINE_60FPS,
    PIPELINE_90FPS,
    RAVG_12MS,
    RAVG_16MS,
    RAVG_8MS,
    SBT,
    SMART_FREQ_CAP,
    SUSTAINED_HIGH_UTIL,
    THERMAL_ROTATION,
    TRAILBLAZER, //
};

mod policy;

/// How long a cluster stays highly loaded before the sustained high utilization reason holds.
const UNCAP_THRES: u64 = 300000000;
/// The utilization, in percent of the capacity at the no-reason frequency, of a loaded CPU.
const UTIL_THRESHOLD: c_ulong = 90;
/// The wakeups in a window below which many big tasks count.
const WAKEUP_CNT: u32 = 100;

/// `fmax_uncap_checkpoint()` of the 6.1 WALT capped again after one second without a reason.
#[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
const LEGACY_FMAX_CAP_HYST_NS: u64 = 1000000000;

/// The size of the dump buffer (C `char reason_dump[1024]`).
const DUMP_LEN: usize = 1024;
/// The `snprintf()` size of each dump line, terminating NUL included.
const LINE_WINDOW: usize = 50;

/// The text of the dump nodes (C `reason_dump`), with a NUL after its 1024 bytes.
///
/// C writes every line at the sum of the untruncated lengths of the lines before it, with
/// `snprintf(reason_dump + pos, 50, ...)`; once that sum nears 1024 it writes past the buffer.
/// This keeps what lands in the 1024 bytes and drops the rest; the proc read shows at most
/// 1024 bytes, which are the same.
struct Dump([u8; DUMP_LEN + 1]);

impl Dump {
    /// Writes `line` at `pos` as `snprintf(dump + pos, 50, ...)` does and returns the position
    /// of the next line (C `pos += snprintf(...)`).
    fn put(&mut self, pos: usize, line: &[u8]) -> usize {
        let shown = line.len().min(LINE_WINDOW - 1);
        for (offset, &byte) in line[..shown].iter().enumerate() {
            if let Some(slot) = self.0[..DUMP_LEN].get_mut(pos + offset) {
                *slot = byte;
            }
        }
        if let Some(slot) = self.0[..DUMP_LEN].get_mut(pos + shown) {
            *slot = 0;
        }
        pos + line.len()
    }

    /// The buffer for `proc_dostring()`: its 1024 bytes when they hold a NUL, else with the
    /// NUL after them, where C's string ran on past the buffer. A read shows the same bytes.
    fn text(&mut self) -> &mut [u8] {
        if self.0[..DUMP_LEN].contains(&0) {
            &mut self.0[..DUMP_LEN]
        } else {
            &mut self.0[..]
        }
    }
}

/// One formatted dump line, long enough for any line.
struct Line {
    bytes: [u8; 96],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            bytes: [0; 96],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        let slot = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        slot.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// The smart freq mutex (C `freq_reason_mutex`): it serializes the sysctl handlers and holds
/// the dump buffer.
static REASONS: StaticMutex<Dump> = StaticMutex::new(Dump([0; DUMP_LEN + 1]));

/// Initializes the smart freq mutex. WALT calls it before it registers the sysctls.
pub(crate) fn init() -> Result {
    REASONS.init(c"freq_reason_mutex")
}

/// C `BIT(reason)`.
fn bit(reason: usize) -> u32 {
    1 << reason
}

/// C `mult_frac(x, n, d)` on unsigned longs. A division by 0 gives 0 and its remainder `x`,
/// as on arm64, where C divides without a check.
fn mult_frac(x: c_ulong, n: c_ulong, d: c_ulong) -> c_ulong {
    let q = x.checked_div(d).unwrap_or(0);
    let r = x.checked_rem(d).unwrap_or(x);
    q.wrapping_mul(n)
        .wrapping_add(r.wrapping_mul(n).checked_div(d).unwrap_or(0))
}

/// Whether the cluster takes the LRPB reason and a CPU of it runs a long running pipeline
/// boost (C `cluster_in_smart_lrpb()`).
pub(crate) fn in_lrpb(cluster: Cluster) -> bool {
    // C indexes default_freq_config by the id without a bound.
    let Some(info) = usize::try_from(cluster.id()).ok().and_then(Info::config) else {
        return false;
    };
    if info.mask() & bit(LRPB) == 0 {
        return false;
    }
    cluster.cpus().any(|cpu| platform::lrb_start(cpu) != 0)
}

/// The frequency of the highest IPC level among the CPUs of the cluster of `curr_cpu` (C
/// `get_cluster_ipc_level_freq()`). A CPU without an IPC update for 8 ms counts as level 0
/// and is marked tickless.
pub(crate) fn ipc_level_freq(curr_cpu: PossibleCpu, time: u64) -> u32 {
    if !platform::init_done() {
        return 0;
    }
    let Some(cluster) = Cluster::of(curr_cpu) else {
        return 0;
    };
    let Some(info) = cluster.info() else {
        return 0;
    };
    if info.ipc_mask() == 0 {
        return 0;
    }

    // C leaves the winning CPU unset for a cluster without CPUs and then reads its per-CPU
    // data; it is the current CPU here.
    let mut winning = curr_cpu;
    let mut index: i32 = 0;
    for cpu in cluster.cpus() {
        let mut level = platform::cpu_ipc_level(cpu) as i32;
        if time.wrapping_sub(platform::last_ipc_update(cpu)) > 7999999 {
            level = 0;
            platform::set_tickless(cpu, true);
        } else {
            platform::set_tickless(cpu, false);
        }
        if level >= index {
            winning = cpu;
            index = level;
        }
    }

    info.set_ipc_level(index as u32);
    platform::trace_ipc_freq(
        cluster.id(),
        winning.id() as i32,
        index,
        info.ipc_freq(index as usize) as u32,
        time,
        platform::ipc_deactivate_ns(winning),
        curr_cpu.id() as i32,
        platform::ipc_cnt(curr_cpu),
    );
    info.ipc_freq(index as usize) as u32
}

/// Recomputes the internal frequency limit of the cluster from its caps, its IPC level and,
/// with the synchronized caps feature, the limit of the next smaller cluster; whether it
/// changed (C `has_internal_freq_limit_changed()`). The limit is stored at each step, as C does.
fn limit_changed(cluster: Cluster) -> bool {
    let Some(info) = cluster.info() else {
        return false;
    };
    let id = cluster.id();
    let old = cluster.limit();

    cluster.set_limit(cluster.max_freq());
    for row in 0..FREQ_CAPS {
        cluster.set_limit(platform::freq_cap(row, id).min(cluster.limit()));
    }

    let ipc_freq = if info.ipc_mask() != 0 {
        info.ipc_freq(info.ipc_level() as usize) as u32
    } else {
        0
    };
    cluster.set_limit(ipc_freq.max(cluster.limit()));

    if id > 0 && platform::sync_freq_cap() {
        if let Some(prev) = cluster.previous() {
            let mut prev_limit = prev.limit() as c_ulong;
            if prev_limit == FREQ_MAX as c_ulong {
                prev_limit = prev.max_possible_freq() as c_ulong;
            }
            if (cluster.limit() as c_ulong) < prev_limit {
                cluster.set_limit(prev_limit as u32);
            }
        }
    }
    cluster.limit() != old
}

/// Updates the CPU capacities of the cluster when its internal frequency limit changed (C
/// `update_smart_freq_capacities_one_cluster()`).
pub(crate) fn update_capacities_one(cluster: Cluster) {
    if !platform::init_done() {
        return;
    }
    if limit_changed(cluster) {
        for cpu in cluster.cpus() {
            platform::update_cpu_capacity(cpu);
        }
    }
}

/// C `update_smart_freq_capacities()`.
pub(crate) fn update_capacities() {
    if !platform::init_done() {
        return;
    }
    for cluster in Cluster::all() {
        update_capacities_one(cluster);
    }
}

/// Activates the current reasons of the cluster, deactivates those whose hysteresis expired
/// and sets its smart freq cap to the highest frequency of the active reasons (C
/// `smart_freq_update_one_cluster()`).
fn update_one(
    cluster: Cluster,
    info: Info,
    reasons: u32,
    wallclock: u64,
    nr_big: i32,
    wakeup_ctr_sum: u32,
) {
    let mut max_cap = info.legacy_freq(NO_REASON);
    // C leaves it unset when no reason allows more than the no-reason frequency and traces it
    // anyway; 0, the no-reason state, is what the cap then is.
    let mut max_reason: i32 = 0;
    let old_freq_cap = platform::freq_cap(SMART_FREQ_CAP, cluster.id()) as c_ulong;

    for i in 0..LEGACY_REASONS {
        let current = reasons & bit(i);
        let mut active = info.active() & bit(i);

        if current != 0 {
            info.set_deactivate(i, 0);
            info.set_active(info.active() | bit(i));
        } else if active != 0 {
            if info.deactivate(i) == 0 {
                info.set_deactivate(i, wallclock);
            } else {
                // The scheduler tick calls this, so a reason deactivates on a tick boundary
                // once its hysteresis has passed.
                let delta = wallclock.wrapping_sub(info.deactivate(i));
                if delta >= info.legacy_hyst(i) {
                    info.set_deactivate(i, 0);
                    info.set_active(info.active() & !bit(i));
                    active &= !bit(i);
                }
            }
        }

        // A reason that is not current is still active within its hysteresis.
        if active != 0 || current != 0 {
            let freq = info.legacy_freq(i);
            if max_cap < freq {
                max_cap = freq;
                max_reason = i as i32;
            }
        }
    }

    platform::trace_freq_uncap(
        cluster.id(),
        nr_big,
        wakeup_ctr_sum,
        reasons,
        info.active(),
        max_cap,
        max_reason,
    );

    if old_freq_cap == max_cap {
        return;
    }
    platform::set_freq_cap(SMART_FREQ_CAP, cluster.id(), max_cap as u32);
    if let Some(cpu) = cluster.cpus().next() {
        platform::run_callback(cpu);
    }
}

/// Whether a CPU of the cluster has stayed above 90% of the capacity at the no-reason
/// frequency for 300 ms of windows (C `thres_based_uncap()`).
fn sustained_load(window_start: u64, cluster: Cluster) -> bool {
    let Some(info) = cluster.info() else {
        return false;
    };
    let tgt_freq = info.legacy_freq(NO_REASON);
    let capacity = cluster.cpus().next().map_or(0, platform::capacity);
    let tgt_cap = mult_frac(capacity, tgt_freq, cluster.max_possible_freq() as c_ulong);

    let mut high_load = false;
    let mut sustained = false;
    for cpu in cluster.cpus() {
        if platform::util(cpu) >= mult_frac(tgt_cap, UTIL_THRESHOLD, 100) as u64 {
            high_load = true;
            let found = cluster.found_ts();
            if found == 0 {
                cluster.set_found_ts(window_start);
            } else if window_start.wrapping_sub(found) >= UNCAP_THRES {
                sustained = true;
            }
            break;
        }
    }
    if !high_load {
        cluster.set_found_ts(0);
    }
    sustained
}

/// The current reasons of a cluster that takes part in more than the no-reason state.
fn current_reasons(cluster: Cluster, mask: u32, sustained: bool, nr_big: i32, wakeups: u32) -> u32 {
    let takes = |reason: usize| mask & bit(reason) != 0;
    let mut reasons = 0;
    if takes(BOOST) && (platform::storage_boost() || platform::full_throttle_boost()) {
        reasons |= bit(BOOST);
    }
    if takes(TRAILBLAZER) && platform::trailblazer_state() != 0 {
        reasons |= bit(TRAILBLAZER);
    }
    if takes(SBT) && platform::prev_is_sbt() {
        reasons |= bit(SBT);
    }
    // C compares the int count with the unsigned threshold as unsigned.
    if takes(BIG_TASKCNT) && nr_big as u32 >= platform::big_tasks() && wakeups < WAKEUP_CNT {
        reasons |= bit(BIG_TASKCNT);
    }
    if takes(SUSTAINED_HIGH_UTIL) && sustained {
        reasons |= bit(SUSTAINED_HIGH_UTIL);
    }
    if takes(PIPELINE_60FPS)
        && platform::pipeline_in_progress()
        && platform::ravg_window() >= RAVG_16MS
    {
        reasons |= bit(PIPELINE_60FPS);
    }
    if takes(PIPELINE_90FPS)
        && platform::pipeline_in_progress()
        && platform::ravg_window() == RAVG_12MS
    {
        reasons |= bit(PIPELINE_90FPS);
    }
    if takes(PIPELINE_120FPS)
        && platform::pipeline_in_progress()
        && platform::ravg_window() == RAVG_8MS
    {
        reasons |= bit(PIPELINE_120FPS);
    }
    if takes(THERMAL_ROTATION) && platform::oscillate_cpu() != -1 {
        reasons |= bit(THERMAL_ROTATION);
    }
    if takes(LRPB) && in_lrpb(cluster) {
        reasons |= bit(LRPB);
    }
    reasons
}

/// Updates the reasons of every cluster; the window rollover calls it from IRQ work (C
/// `smart_freq_update_reason_common()`).
pub(crate) fn update_reasons(wallclock: u64, nr_big: i32, wakeup_ctr_sum: u32) {
    if !platform::init_done() {
        return;
    }

    let mut sustained = false;
    for cluster in Cluster::all() {
        sustained |= sustained_load(wallclock, cluster);
    }

    for cluster in Cluster::all() {
        let Some(info) = cluster.info() else {
            continue;
        };
        let mask = info.mask();
        let mut reasons = 0;
        if mask & bit(NO_REASON) != 0 {
            reasons |= bit(NO_REASON);
        }
        // With only the no-reason state the other checks are skipped; the reasons then hold
        // it, so the active reasons are not needed.
        let active = if mask == bit(NO_REASON) {
            0
        } else {
            reasons |= current_reasons(cluster, mask, sustained, nr_big, wakeup_ctr_sum);
            info.active()
        };
        if reasons != 0 || active != 0 {
            update_one(cluster, info, reasons, wallclock, nr_big, wakeup_ctr_sum);
        }
    }
}

/// Sets up the smart freq state of every cluster, then the defaults of the SoC `name`, and
/// publishes it (C `smart_freq_init()`).
pub(crate) fn configure(name: Option<&CStr>) {
    // C writes past default_freq_config for a fifth cluster; this stops there.
    for (index, cluster) in Cluster::all().enumerate() {
        let Some(info) = Info::config(index) else {
            break;
        };
        cluster.attach(info);
        info.set_mask(bit(NO_REASON));
        info.set_active(0);
        info.set_min_cycles(100);
        info.set_ipc_mask(0);
        platform::set_freq_cap(SMART_FREQ_CAP, cluster.id(), FREQ_MAX);
        info.clear();
        for reason in 0..LEGACY_REASONS {
            info.set_legacy_freq(reason, FREQ_MAX as c_ulong);
        }
        for level in 0..IPC_LEVELS {
            info.set_ipc_freq(level, FREQ_MAX as c_ulong);
            for id in 0..4 {
                platform::set_ipc_freq_level(id, level, FREQ_MAX);
            }
        }
    }

    // Keep the defaults when socinfo is not available or the SoC is not known.
    if let Some(defaults) = name.and_then(|name| policy::clusters(name.to_bytes())) {
        for cluster in Cluster::all() {
            let Ok(id) = usize::try_from(cluster.id()) else {
                continue;
            };
            let (Some(soc), Some(info)) = (defaults.get(id), cluster.info()) else {
                continue;
            };
            info.set_legacy_freq(NO_REASON, soc.freq as c_ulong);
            info.set_legacy_hyst(SUSTAINED_HIGH_UTIL, soc.hyst[0]);
            info.set_legacy_hyst(BIG_TASKCNT, soc.hyst[1]);
            info.set_legacy_hyst(TRAILBLAZER, soc.hyst[2]);
            info.set_mask(info.mask() | soc.reasons);
            if let Some(ipc) = &soc.ipc {
                for (level, &value) in ipc.levels.iter().enumerate() {
                    platform::set_ipc_level(id, level, value);
                }
                for (level, &value) in ipc.levels.iter().enumerate() {
                    info.set_ipc(level, value as c_ulong);
                }
                info.set_ipc_mask(IPC_PARTICIPATION);
                info.set_min_cycles(ipc.min_cycles as c_ulong);
            }
        }
    }

    platform::set_init_done();
    update_capacities();
}

/// Fills the dump buffer with one line per reason of every cluster and reads it with
/// `proc_dostring()`, under the smart freq mutex (C `sched_smart_freq_legacy_dump_handler()` and
/// `sched_smart_freq_ipc_dump_handler()`).
fn dump(request: &mut Request<'_>, ipc: bool) -> Result<i32> {
    if !platform::init_done() {
        return Err(EINVAL);
    }
    let mut buffer = REASONS.lock()?;
    let mut pos = 0;
    for j in 0..platform::cluster_count() {
        // C reads past default_freq_config for a fifth cluster; this stops there.
        let Some(info) = Info::config(j as usize) else {
            break;
        };
        let lines = if ipc { IPC_LEVELS } else { LEGACY_REASONS };
        for i in 0..lines {
            let mut line = Line::new();
            // The line always fits, so formatting cannot fail.
            let _ = if ipc {
                let on = i32::from(info.ipc_mask() & bit(i) != 0);
                writeln!(
                    line,
                    "{j}:{i}:{}:{}:{}:{on}",
                    info.ipc(i),
                    info.ipc_freq(i),
                    info.ipc_hyst(i)
                )
            } else {
                let on = i32::from(info.mask() & bit(i) != 0);
                writeln!(
                    line,
                    "{j}:{i}:{}:{}:{on}",
                    info.legacy_freq(i),
                    info.legacy_hyst(i)
                )
            };
            pos = buffer.put(pos, line.as_bytes());
        }
    }
    request.string(buffer.text())?;
    Ok(0)
}

/// Reads `sched_smart_freq_dump_legacy_reason`: per line the cluster, the legacy reason, its
/// frequency, its hysteresis and whether the cluster takes part in it.
pub(crate) fn sched_smart_freq_legacy_dump_handler(request: &mut Request<'_>) -> Result<i32> {
    dump(request, false)
}

/// Reads `sched_smart_freq_dump_ipc_reason`: per line the cluster, the IPC level, its IPC
/// threshold, frequency and hysteresis and whether the cluster takes part in it.
pub(crate) fn sched_smart_freq_ipc_dump_handler(request: &mut Request<'_>) -> Result<i32> {
    dump(request, true)
}

/// `legacy_freq_levels`: a read dumps the legacy reasons; a write takes pairs of reason and
/// frequency, sets each reason's frequency and adds it to the participation mask, and returns
/// the number of reasons set (C returns that count, which the write call then reports as the
/// bytes written). A no-reason frequency at most that of IPC_B also sets IPC_A's.
pub(crate) fn sched_smart_freq_legacy_freq_handler(request: &mut Request<'_>) -> Result<i32> {
    if !platform::init_done() {
        return Err(EINVAL);
    }
    if !request.is_write() {
        return dump(request, false);
    }

    let mut val = [-1i32; LEGACY_REASONS * 2];
    request.ints(&mut val)?;

    // Reject all on an odd count or a reason out of range.
    let mut no_reason_freq: c_ulong = 0;
    let mut size = 0;
    for i in 0..val.len() {
        if val[i] == -1 {
            break;
        }
        if i % 2 == 0 && (val[i] < 0 || val[i] >= LEGACY_REASONS as i32) {
            return Err(EINVAL);
        }
        if i % 2 == 0 && val[i] == NO_REASON as i32 && val[i + 1] != -1 {
            // C converts the int to unsigned long: a negative value sign-extends.
            no_reason_freq = val[i + 1] as c_ulong;
        }
        size += 1;
    }
    if size % 2 != 0 {
        return Err(EINVAL);
    }

    let _guard = REASONS.lock()?;
    // Every entry that names this handler has one of the four arrays; C would index
    // default_freq_config[-1] for another.
    let Some(id) = platform::legacy_entry(request) else {
        return Ok(0);
    };
    let Some(info) = Info::config(id) else {
        return Ok(0);
    };

    // NO_REASON and IPC_A must stay the same and IPC frequencies increase: take the no-reason
    // frequency for both only when it is at most IPC_B's.
    if no_reason_freq != 0 && info.ipc_mask() != 0 && no_reason_freq <= info.ipc_freq(IPC_B) {
        info.set_legacy_freq(NO_REASON, no_reason_freq);
        info.set_ipc_freq(IPC_A, no_reason_freq);
        platform::set_ipc_freq_level(id, IPC_A, no_reason_freq as u32);
    }

    let mut writes = 0;
    for i in (0..size).step_by(2) {
        if val[i] == NO_REASON as i32 {
            continue;
        }
        let reason = val[i] as usize;
        info.set_legacy_freq(reason, val[i + 1] as c_ulong);
        info.set_mask(info.mask() | bit(reason));
        writes += 1;
    }
    Ok(writes)
}

/// `/proc/sys/walt/sched_fmax_cap` of the 6.1 WALT, kept for the userspace of devices that
/// shipped with it. It takes one frequency per cluster. Each cluster runs at most at that
/// frequency until boost, sustained high utilization or many big tasks lift the cap.
///
/// The 6.12 WALT implements the same rule with the legacy smart_freq reasons. A write here
/// sets the cluster's NO_REASON frequency and makes those three reasons lift it. A value at
/// or above FREQ_QOS_MAX_DEFAULT_VALUE leaves the cluster uncapped.
#[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
pub(crate) fn sched_fmax_cap_handler(request: &mut Request<'_>) -> Result<i32> {
    const UNCAP_REASONS: [usize; 3] = [BOOST, SUSTAINED_HIGH_UTIL, BIG_TASKCNT];

    let count = platform::cluster_count();
    if count <= 0 || !platform::init_done() {
        return Err(EINVAL);
    }
    let _guard = REASONS.lock()?;
    if !request.is_write() {
        request.parse()?;
        return Ok(0);
    }

    // C leaves the values that the write does not give uninitialized; they are 0 here. It
    // also has room for four clusters only.
    let mut val = [0i32; platform::CLUSTERS];
    let given = (count as usize).min(platform::CLUSTERS);
    request.ints(&mut val[..given])?;
    if val[..given].iter().any(|&value| value < 0) {
        return Err(EINVAL);
    }

    for cluster in Cluster::all() {
        let id = cluster.id();
        let (Some(info), Some(&value)) = (
            cluster.info(),
            usize::try_from(id).ok().and_then(|id| val.get(id)),
        ) else {
            continue;
        };
        platform::set_fmax_cap(id, value as u32);
        info.set_legacy_freq(NO_REASON, value as c_ulong);
        if value as u32 >= FREQ_MAX {
            continue;
        }
        for reason in UNCAP_REASONS {
            info.set_mask(info.mask() | bit(reason));
            if info.legacy_hyst(reason) == 0 {
                info.set_legacy_hyst(reason, LEGACY_FMAX_CAP_HYST_NS);
            }
        }
    }
    Ok(0)
}

/// `ipc_levels`: the IPC thresholds of the cluster's levels, in increasing order and below the
/// first level that the write leaves as it is.
pub(crate) fn sched_smart_freq_ipc_levels_handler(request: &mut Request<'_>) -> Result<i32> {
    if !platform::init_done() {
        return Err(EINVAL);
    }
    let _guard = REASONS.lock()?;
    if !request.is_write() {
        request.parse()?;
        return Ok(0);
    }

    // UINT_MAX marks a value that the write does not give.
    let mut raw = [-1i32; IPC_LEVELS];
    request.ints(&mut raw)?;
    let val = raw.map(|value| value as u32);

    // Every entry that names this handler has one of the four arrays; C would index
    // default_freq_config[-1] for another.
    let Some(id) = platform::ipc_levels_entry(request) else {
        return Err(EINVAL);
    };
    let Some(info) = Info::config(id) else {
        return Err(EINVAL);
    };

    let mut count = 1;
    for i in 1..IPC_LEVELS {
        if val[i] == u32::MAX {
            break;
        }
        if val[i] < val[i - 1] {
            return Err(EINVAL);
        }
        count += 1;
    }
    if count != IPC_LEVELS && info.ipc(count) < val[count - 1] as c_ulong {
        return Err(EINVAL);
    }

    for (level, &value) in val.iter().enumerate() {
        if value == u32::MAX {
            break;
        }
        info.set_ipc(level, value as c_ulong);
        platform::set_ipc_level(id, level, value);
    }
    Ok(0)
}

/// `ipc_freq_levels`: the frequency of each IPC level, in increasing order; the first is also
/// the no-reason frequency. A write that fails after the cluster is known leaves the cluster
/// out of IPC smart freq, as in C.
pub(crate) fn sched_smart_freq_ipc_handler(request: &mut Request<'_>) -> Result<i32> {
    if !platform::init_done() || !platform::amu() {
        return Err(EINVAL);
    }
    let _guard = REASONS.lock()?;
    if !request.is_write() {
        request.parse()?;
        return Ok(0);
    }

    // C leaves the values that the write does not give uninitialized; they are 0 here.
    let mut val = [0i32; IPC_LEVELS];
    request.ints(&mut val)?;

    let Some(id) = platform::ipc_freq_entry(request) else {
        return Err(EINVAL);
    };
    let Some(info) = Info::config(id) else {
        return Err(EINVAL);
    };
    info.set_ipc_mask(0);

    if val[0] < 0 {
        return Err(EINVAL);
    }
    let no_reason_freq = val[0] as c_ulong;

    // Every frequency is at least the no-reason one, in increasing order.
    if val.windows(2).any(|pair| pair[1] < pair[0]) {
        return Err(EINVAL);
    }

    info.set_legacy_freq(NO_REASON, no_reason_freq);
    for (level, &value) in val.iter().enumerate() {
        info.set_ipc_freq(level, value as c_ulong);
        platform::set_ipc_freq_level(id, level, value as u32);
    }
    info.set_ipc_mask(IPC_PARTICIPATION);
    Ok(0)
}

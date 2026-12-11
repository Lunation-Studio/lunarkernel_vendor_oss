// SPDX-License-Identifier: GPL-2.0-only

//! Cluster core control. Policy changes are evaluated on window rollover and on demand.
#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicU32,
    AtomicU64,
    Ordering::{
        Acquire,
        Relaxed,
        Release, //
    }, //
};

use lunar::prelude::*;

use crate::ffi::core_ctl as env;

mod enforce;
mod need;
pub(crate) mod sysfs;

const CLUSTERS: usize = env::CLUSTERS;
const CPUS: usize = env::CPUS;
const CLUSTER_CPUS: usize = env::CLUSTER_CPUS;

#[derive(Clone, Copy)]
pub(crate) struct Mask(pub(crate) u64);

impl Mask {
    const EMPTY: Self = Self(0);

    #[inline(always)]
    fn count(self) -> u32 {
        env::mask_weight(self)
    }

    #[inline(always)]
    pub(crate) fn has(self, cpu: u32) -> bool {
        self.0 & 1u64.rotate_left(cpu) != 0
    }

    fn insert(&mut self, cpu: u32) {
        self.0 |= 1u64.rotate_left(cpu);
    }

    fn remove(&mut self, cpu: u32) {
        self.0 &= !1u64.rotate_left(cpu);
    }
}

impl Iterator for Mask {
    type Item = u32;

    #[inline(always)]
    fn next(&mut self) -> Option<u32> {
        let bits = self.0 & env::all_mask().0;
        if bits == 0 {
            return None;
        }
        self.0 = bits & bits.wrapping_sub(1);
        Some(bits.trailing_zeros())
    }
}

#[derive(Clone, Copy)]
struct Lru {
    cpus: [u32; CLUSTER_CPUS],
    count: usize,
}

impl Lru {
    const EMPTY: Self = Self {
        cpus: [0; CLUSTER_CPUS],
        count: 0,
    };

    fn add(&mut self, cpu: u32) {
        if let Some(slot) = self.cpus.get_mut(self.count) {
            *slot = cpu;
            self.count += 1;
        }
    }

    #[inline(always)]
    fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.cpus.iter().take(self.count).copied()
    }

    fn move_to_tail(&mut self, cpu: u32) {
        let Some(cpus) = self.cpus.get_mut(..self.count) else {
            return;
        };
        if let Some(position) = cpus.iter().position(|&id| id == cpu) {
            let mut previous = cpu;
            for entry in cpus.iter_mut().skip(position).rev() {
                core::mem::swap(entry, &mut previous);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CpuState {
    cluster: Option<usize>,
    busy: bool,
    not_preferred: bool,
    disabled: bool,
}

impl CpuState {
    const EMPTY: Self = Self {
        cluster: None,
        busy: false,
        not_preferred: false,
        disabled: false,
    };
}

#[derive(Clone, Copy)]
struct Runtime {
    lru: Lru,
    need_ts: i64,
    nrrun: i32,
    max_nr: u32,
    nr_assist: u32,
    nr_busy: u32,
    strict_nrrun: u32,
    nr_not_preferred: u32,
}

impl Runtime {
    const EMPTY: Self = Self {
        lru: Lru::EMPTY,
        need_ts: 0,
        nrrun: 0,
        max_nr: 0,
        nr_assist: 0,
        nr_busy: 0,
        strict_nrrun: 0,
        nr_not_preferred: 0,
    };
}

pub(crate) struct State {
    clusters: [Runtime; CLUSTERS],
    cpus: [CpuState; CPUS],
}

impl State {
    pub(crate) const EMPTY: Self = Self {
        clusters: [Runtime::EMPTY; CLUSTERS],
        cpus: [CpuState::EMPTY; CPUS],
    };
}

struct Cluster {
    inited: AtomicBool,
    first_cpu: AtomicU32,
    cpu_mask: AtomicU64,
    num_cpus: AtomicU32,
    min_cpus: AtomicU32,
    min_partial_cpus: AtomicU32,
    max_cpus: AtomicU32,
    offline_delay_ms: AtomicU32,
    up: [AtomicU32; CLUSTER_CPUS],
    down: [AtomicU32; CLUSTER_CPUS],
    active_cpus: AtomicU32,
    need_cpus: AtomicU32,
    task_thres: AtomicU32,
    nr_big: AtomicU32,
    enable: AtomicBool,
    boost: AtomicU32,
    nrrun_mask: AtomicU64,
    nrrun_misfit_mask: AtomicU64,
    nrrun_min_misfit: AtomicU32,
    assist_mask: AtomicU64,
    assist_misfit_mask: AtomicU64,
    assist_min_misfit: AtomicU32,
}

impl Cluster {
    const EMPTY: Self = Self {
        inited: AtomicBool::new(false),
        first_cpu: AtomicU32::new(0),
        cpu_mask: AtomicU64::new(0),
        num_cpus: AtomicU32::new(0),
        min_cpus: AtomicU32::new(0),
        min_partial_cpus: AtomicU32::new(0),
        max_cpus: AtomicU32::new(0),
        offline_delay_ms: AtomicU32::new(0),
        up: [const { AtomicU32::new(0) }; CLUSTER_CPUS],
        down: [const { AtomicU32::new(0) }; CLUSTER_CPUS],
        active_cpus: AtomicU32::new(0),
        need_cpus: AtomicU32::new(0),
        task_thres: AtomicU32::new(0),
        nr_big: AtomicU32::new(0),
        enable: AtomicBool::new(false),
        boost: AtomicU32::new(0),
        nrrun_mask: AtomicU64::new(0),
        nrrun_misfit_mask: AtomicU64::new(0),
        nrrun_min_misfit: AtomicU32::new(0),
        assist_mask: AtomicU64::new(0),
        assist_misfit_mask: AtomicU64::new(0),
        assist_min_misfit: AtomicU32::new(0),
    };

    #[inline(always)]
    fn mask(&self) -> Mask {
        Mask(self.cpu_mask.load(Relaxed))
    }

    #[inline(always)]
    fn active(&self) -> u32 {
        need::active_count(self.mask())
    }

    #[inline(always)]
    fn adjustment_possible(&self, need: u32, active: u32) -> bool {
        need < active || (need > active && self.paused() != 0)
    }

    #[inline(always)]
    fn paused(&self) -> u32 {
        Mask(self.mask().0 & (env::claimed(false).0 | env::claimed(true).0)).count()
    }

    #[inline(always)]
    fn limits(&self, need: u32) -> u32 {
        if !self.enable.load(Relaxed) || env::quiet() {
            self.num_cpus.load(Relaxed)
        } else {
            need.max(self.min_cpus.load(Relaxed))
                .min(self.max_cpus.load(Relaxed))
        }
    }
}

pub(crate) struct ClusterReady(());

static CLUSTER_STATE: [Cluster; CLUSTERS] = [const { Cluster::EMPTY }; CLUSTERS];
static BUSY_PCT: [AtomicU32; CPUS] = [const { AtomicU32::new(0) }; CPUS];
static NUM_CLUSTERS: env::ClusterCount = env::ClusterCount::new();
static INITIALIZED: AtomicBool = AtomicBool::new(false);
static ASSIST_READY: AtomicBool = AtomicBool::new(false);
static CHECK_TIMESTAMP: AtomicU64 = AtomicU64::new(0);
static LAST_NR_BIG: AtomicU32 = AtomicU32::new(0);
static SBT_WINDOWS: AtomicI32 = AtomicI32::new(0);

#[inline(always)]
fn clusters() -> core::slice::Iter<'static, Cluster> {
    NUM_CLUSTERS.prefix(&CLUSTER_STATE).iter()
}

pub(crate) fn init() -> Result {
    env::init_thread()?;
    for mask in env::topology() {
        if let Err(error) = init_cluster(mask) {
            env::log_group_error(error.to_errno());
        }
    }
    INITIALIZED.store(true, Release);
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    env::register_update();
    Ok(())
}

fn init_cluster(mask: Mask) -> Result {
    let first_cpu = mask.0.trailing_zeros();
    if clusters().any(|cluster| cluster.first_cpu.load(Relaxed) == first_cpu) {
        return Ok(());
    }
    if env::cpu_device(first_cpu).is_none() {
        return Err(ENODEV);
    }
    env::log_group(first_cpu);
    let index = NUM_CLUSTERS.get();
    let Some(cluster) = CLUSTER_STATE.get(index) else {
        env::log_cluster_limit();
        return Err(EINVAL);
    };
    NUM_CLUSTERS.publish(index + 1);
    let count = mask.count();
    cluster.cpu_mask.store(mask.0, Relaxed);
    cluster.num_cpus.store(count, Relaxed);
    if count as usize > CLUSTER_CPUS {
        env::log_cpu_limit();
        return Err(EINVAL);
    }
    cluster.first_cpu.store(first_cpu, Relaxed);
    cluster.min_cpus.store(1, Relaxed);
    cluster.max_cpus.store(count, Relaxed);
    cluster.need_cpus.store(count, Relaxed);
    cluster.offline_delay_ms.store(100, Relaxed);
    cluster.task_thres.store(u32::MAX, Relaxed);
    let default_mask = env::default_mask().0;
    cluster.nrrun_mask.store(default_mask, Relaxed);
    cluster.nrrun_misfit_mask.store(default_mask, Relaxed);
    cluster.assist_mask.store(default_mask, Relaxed);
    cluster.assist_misfit_mask.store(default_mask, Relaxed);

    let mut lru = Lru::EMPTY;
    let mut configured = [CpuState::EMPTY; CPUS];
    for cpu in mask {
        env::log_cpu_init(cpu);
        if let Some(state) = configured.get_mut(cpu as usize) {
            state.cluster = Some(index);
            state.disabled = env::cpu_device(cpu).unwrap_or(false);
            lru.add(cpu);
        }
    }
    {
        let mut state = env::lock();
        if let Some(runtime) = state.clusters.get_mut(index) {
            runtime.lru = lru;
            runtime.nrrun = count as i32;
        }
        for (slot, new) in state.cpus.iter_mut().zip(configured) {
            if new.cluster.is_some() {
                *slot = new;
            }
        }
    }
    cluster.active_cpus.store(cluster.active(), Relaxed);
    cluster.inited.store(true, Release);
    env::attach_sysfs(first_cpu, index)
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn set_busy(flag: u32, value: u32) {
    if NUM_CLUSTERS.get() == 0 {
        return;
    }
    let _state = env::lock();
    for cluster in clusters() {
        let thresholds = if flag == 1 {
            &cluster.up
        } else {
            &cluster.down
        };
        for entry in thresholds
            .iter()
            .take(cluster.num_cpus.load(Relaxed) as usize)
        {
            entry.store(value, Relaxed);
        }
    }
}

#[inline(always)]
fn cluster_boost(cluster: &Cluster, boost: bool, changed: &mut bool) -> i32 {
    let previous = cluster.boost.load(Relaxed);
    if !boost && previous == 0 {
        return EINVAL.to_errno();
    }
    let next = if boost {
        previous.wrapping_add(1)
    } else {
        previous - 1
    };
    cluster.boost.store(next, Relaxed);
    *changed = if boost { previous == 0 } else { next == 0 };
    0
}

pub(crate) fn set_cluster_boost(index: i32, boost: bool) -> i32 {
    let Some(cluster) = NUM_CLUSTERS.slot(&CLUSTER_STATE, index as usize) else {
        return EINVAL.to_errno();
    };
    let mut changed = false;
    let result = {
        let _state = env::lock();
        cluster_boost(cluster, boost, &mut changed)
    };
    if changed {
        param_changed(index as usize, cluster);
    }
    result
}

/// Raises (`boost`) or drops one boost reference of every cluster (C `core_ctl_set_boost()`).
#[inline(always)]
pub(crate) fn set_boost(boost: bool) -> i32 {
    if env::disabled() {
        return EAGAIN.to_errno();
    }
    if !INITIALIZED.load(Acquire) {
        return 0;
    }
    let mut changed = false;
    let mut result = 0;
    let mut last = None;
    {
        let _state = env::lock();
        for cluster in clusters() {
            result = cluster_boost(cluster, boost, &mut changed);
            last = Some(cluster);
        }
    }
    if changed {
        update_clusters();
    }
    if let Some(last) = last {
        env::trace_boost(last.boost.load(Relaxed), result);
    }
    result
}

#[inline(always)]
fn param_changed(index: usize, cluster: &Cluster) {
    if let Some(ready) = need::evaluate(index, cluster, env::clock()) {
        env::wake_thread(ready);
    }
}

#[inline(always)]
fn update_clusters() {
    let slots = NUM_CLUSTERS.prefix(&CLUSTER_STATE);
    for index in 0..slots.len() {
        param_changed(index, &slots[index]);
    }
}

pub(crate) fn update() {
    if INITIALIZED.load(Acquire) {
        update_clusters();
    }
}

#[inline(always)]
pub(crate) fn check(window: u64, wakeups: u32) {
    if !INITIALIZED.load(Acquire) {
        return;
    }
    if !ASSIST_READY.load(Relaxed) {
        let possible = env::possible().count();
        ASSIST_READY.store(
            clusters().all(|cluster| {
                Mask(cluster.nrrun_mask.load(Relaxed)).count() <= possible
                    && Mask(cluster.nrrun_misfit_mask.load(Relaxed)).count() <= possible
                    && Mask(cluster.assist_mask.load(Relaxed)).count() <= possible
                    && Mask(cluster.assist_misfit_mask.load(Relaxed)).count() <= possible
            }),
            Relaxed,
        );
        return;
    }
    if window == CHECK_TIMESTAMP.load(Relaxed) && !env::quiet() {
        return;
    }
    CHECK_TIMESTAMP.store(window, Relaxed);

    {
        let state = env::lock();
        for cpu in env::possible() {
            if let Some((data, pct)) = state.cpus.get(cpu as usize).zip(BUSY_PCT.get(cpu as usize))
            {
                if data.cluster.is_some() {
                    pct.store(env::util_pct(cpu), Relaxed);
                }
            }
        }
    }
    need::update(window, wakeups);
    let mut adjust = false;
    for (index, cluster) in clusters().enumerate() {
        adjust |= need::evaluate(index, cluster, window).is_some();
    }
    if adjust {
        enforce::apply();
    }
    if env::has_notifier() {
        env::notify(LAST_NR_BIG.load(Relaxed));
    }
    env::sbt_ctl_check(wakeups);
}

#[inline(always)]
pub(crate) fn sbt_check(wakeups: u32) {
    let count = env::sched_clusters();
    let big = CLUSTER_STATE
        .get(count.wrapping_sub(1))
        .map_or(0, |cluster| cluster.nr_big.load(Relaxed));
    let previous = env::sbt_flag(false);
    let windows = SBT_WINDOWS.load(Relaxed);
    let now = env::sbt_enabled()
        && LAST_NR_BIG.load(Relaxed) == 1
        && big == 1
        && wakeups <= 45
        && non_large_idle(env::non_large_mask(count))
        && env::large_busy();
    env::trace_sbt(previous, now, windows, big as i32);
    env::set_sbt_flag(true, now);

    if env::sbt_mask().count() != 0 {
        if previous == now {
            let delay = env::sbt_delay();
            if (windows as u32) < delay as u32 {
                SBT_WINDOWS.store(delay, Relaxed);
            }
            return;
        }
        if now {
            SBT_WINDOWS.store(windows.wrapping_sub(1), Relaxed);
            if windows > 0 {
                return;
            }
        }
        let mut mask = env::sbt_mask();
        env::halt_sbt(&mut mask, now);
        SBT_WINDOWS.store(env::sbt_delay(), Relaxed);
    }
    env::set_sbt_flag(false, now);
}

#[inline(always)]
fn non_large_idle(mask: Mask) -> bool {
    mask.into_iter().all(|cpu| busy_pct(cpu) <= 20)
}

#[inline(always)]
fn busy_pct(cpu: u32) -> u32 {
    BUSY_PCT
        .get(cpu as usize)
        .map_or(0, |pct| pct.load(Relaxed))
}

pub(crate) fn run_adjustment() {
    enforce::apply();
}

#[lunar::export(c_header)]
pub(crate) fn core_ctl_set_boost(boost: bool) -> i32 {
    set_boost(boost)
}

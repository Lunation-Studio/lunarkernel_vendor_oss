// SPDX-License-Identifier: GPL-2.0-only

//! The SoC configuration's C-visible data, the globals that it initializes, the SoC name and the
//! C entry points.

use core::{
    ffi::CStr,
    mem::size_of,
    ptr::{
        addr_of,
        addr_of_mut, //
    }, //
};
use lunar::{
    bindings,
    cpumask::{
        self,
        Cpumask, //
    },
    ffi::c_ulong, //
};

use super::generated as c;

pub(crate) const CLUSTERS: usize = c::MAX_CLUSTERS as usize;
pub(crate) const CPUS: usize = c::WALT_NR_CPUS as usize;
pub(crate) const MARGIN_LEVELS: usize = c::MAX_MARGIN_LEVELS as usize;
pub(crate) const FREQ_CAPS: usize = c::freq_caps_MAX_FREQ_CAP as usize;
pub(crate) const LEGACY_REASONS: usize = c::smart_freq_legacy_reason_LEGACY_SMART_FREQ as usize;

pub(crate) const PIPELINE_60FPS: usize =
    c::smart_freq_legacy_reason_PIPELINE_60FPS_OR_LESSER_SMART_FREQ as usize;

pub(crate) const BUSY_THRESHOLDS: usize = c::NUM_PIPELINE_BUSY_THRES as usize;
pub(crate) const LOAD_SYNC_SETTINGS: usize = c::NUM_LOAD_SYNC_SETTINGS as usize;
const TABLE_ENTRIES: usize = c::MAX_FREQ_TABLE_ENTRIES as usize;
const MASK_WORDS: usize = size_of::<bindings::cpumask>() / size_of::<c_ulong>();

/// C `DEFAULT_SCHED_RAVG_WINDOW`.
pub(crate) const RAVG_WINDOW: u32 = c::WALT_CONFIG_RAVG_WINDOW;
/// C `DEFAULT_SCHED_RAVG_WINDOW / NUM_LOAD_INDICES`.
pub(crate) const LOAD_GRANULE: u32 = c::WALT_CONFIG_LOAD_GRANULE;
/// C `HZ / NR_WINDOWS_PER_SEC`.
pub(crate) const WINDOW_TICKS: u32 = c::WALT_CONFIG_WINDOW_TICKS;
/// C `FREQ_QOS_MAX_DEFAULT_VALUE`.
pub(crate) const FREQ_MAX: u32 = c::WALT_CONFIG_FREQ_MAX;
/// C `walt_debug_initial_values()`.
pub(crate) const PANIC_ON_BUG: u32 = c::WALT_CONFIG_PANIC_ON_BUG;
pub(crate) const STATS_MAX_RECENT_AVG: u32 = c::WINDOW_STATS_MAX_RECENT_AVG;
pub(crate) const MANY_WAKEUP: u32 = c::WALT_MANY_WAKEUP_DEFAULT;
pub(crate) const IDLE_ENOUGH: u32 = c::SCHED_IDLE_ENOUGH_DEFAULT;
pub(crate) const CLUSTER_UTIL_THRES_PCT: u32 = c::SCHED_CLUSTER_UTIL_THRES_PCT_DEFAULT;

/// The SoC feature bits of `soc_flags` (C `SOC_ENABLE_*`).
pub(crate) const CONSERVATIVE_BOOST_TOPAPP: c_ulong =
    c::WALT_CONFIG_CONSERVATIVE_BOOST_TOPAPP as c_ulong;

pub(crate) const CONSERVATIVE_BOOST_FG: c_ulong = c::WALT_CONFIG_CONSERVATIVE_BOOST_FG as c_ulong;
pub(crate) const UCLAMP_BOOSTED: c_ulong = c::WALT_CONFIG_UCLAMP_BOOSTED as c_ulong;
pub(crate) const PER_TASK_BOOST_ON_MID: c_ulong = c::WALT_CONFIG_PER_TASK_BOOST_ON_MID as c_ulong;
pub(crate) const SILVER_RT_SPREAD: c_ulong = c::WALT_CONFIG_SILVER_RT_SPREAD as c_ulong;
pub(crate) const BOOST_TO_NEXT_CLUSTER: c_ulong = c::WALT_CONFIG_BOOST_TO_NEXT_CLUSTER as c_ulong;
pub(crate) const SW_CYCLE_COUNTER: c_ulong = c::WALT_CONFIG_SW_CYCLE_COUNTER as c_ulong;

pub(crate) const COLOCATION_PLACEMENT_BOOST: c_ulong =
    c::WALT_CONFIG_COLOCATION_PLACEMENT_BOOST as c_ulong;

pub(crate) const FT_BOOST_TO_ALL: c_ulong = c::WALT_CONFIG_FT_BOOST_TO_ALL as c_ulong;
pub(crate) const PIPELINE_SWAPPING: c_ulong = c::WALT_CONFIG_PIPELINE_SWAPPING as c_ulong;
pub(crate) const THERMAL_HALT_LOW_FREQ: c_ulong = c::WALT_CONFIG_THERMAL_HALT_LOW_FREQ as c_ulong;

pub(crate) const SINGLE_THREAD_PIPELINE_PINNING: c_ulong =
    c::WALT_CONFIG_SINGLE_THREAD_PIPELINE_PINNING as c_ulong;

/// The WALT feature bits of `sysctl_walt_features` (C `WALT_FEAT_*`).
pub(crate) const FEAT_TRAILBLAZER: u32 = c::WALT_CONFIG_FEAT_TRAILBLAZER;
pub(crate) const FEAT_SYNC_FREQ_CAP: u32 = c::WALT_CONFIG_FEAT_SYNC_FREQ_CAP;
pub(crate) const FEAT_TOPAPP_BASED_HISPEED: u32 = c::WALT_CONFIG_FEAT_TOPAPP_BASED_HISPEED;

/// C `CPU_MASK_NONE`.
const EMPTY: bindings::cpumask = bindings::cpumask {
    bits: [0; MASK_WORDS],
};

macro_rules! scalars {
    ($($name:ident: $ty:ty = $place:expr;)*) => {$(
        pub(crate) fn $name() -> Var<$ty> {
            Var(addr_of_mut!($place))
        }
    )*};
}

macro_rules! arrays {
    ($($name:ident: [$ty:ty; $len:ident] = $place:expr;)*) => {$(
        pub(crate) fn $name() -> Vars<$ty, $len> {
            Vars(addr_of_mut!($place))
        }
    )*};
}

/// A global scalar that the configuration initializes, C data or Rust storage that C declares.
#[derive(Clone, Copy)]
pub(crate) struct Var<T: Copy>(*mut T);

impl<T: Copy> Var<T> {
    pub(crate) fn get(self) -> T {
        // SAFETY: A `Var` points to permanent, aligned storage of a `T`. The configuration runs
        // in WALT's initialization before the sysctls and the scheduler hooks that also access
        // it, and loads it with a plain load as C does.
        unsafe { self.0.read() }
    }

    pub(crate) fn set(self, value: T) {
        // SAFETY: As in `get`; C stores with a plain store.
        unsafe { self.0.write(value) };
    }
}

/// A global array that the configuration initializes.
#[derive(Clone, Copy)]
pub(crate) struct Vars<T: Copy, const N: usize>(*mut [T; N]);

impl<T: Copy, const N: usize> Vars<T, N> {
    /// Element `index` (C `array[index]`), which must be below `N`.
    pub(crate) fn at(self, index: usize) -> Var<T> {
        assert!(index < N);
        Var(self.0.cast::<T>().wrapping_add(index))
    }
}

impl<T: Copy, const N: usize, const M: usize> Vars<[T; M], N> {
    /// Row `index` of a two-dimensional array (C `array[index]`), which must be below `N`.
    pub(crate) fn row(self, index: usize) -> Vars<T, M> {
        assert!(index < N);
        Vars(self.0.cast::<[T; M]>().wrapping_add(index))
    }
}

/// A CPU mask that the configuration sets up.
#[derive(Clone, Copy)]
pub(crate) enum Mask {
    /// C `asym_cap_sibling_cpus`.
    AsymCapSibling,
    /// C `pipeline_sync_cpus`.
    PipelineSync,
    /// C `storage_boost_cpus`.
    StorageBoost,
}

impl Mask {
    fn raw(self) -> *mut bindings::cpumask {
        match self {
            Self::AsymCapSibling => addr_of_mut!(asym_cap_sibling_cpus),
            Self::PipelineSync => addr_of_mut!(pipeline_sync_cpus),
            Self::StorageBoost => addr_of_mut!(storage_boost_cpus),
        }
    }

    fn with(self, apply: impl FnOnce(&mut Cpumask)) {
        // SAFETY: The mask is permanent. The configuration runs in WALT's initialization before
        // the scheduler hooks that read the mask; the sources that the callers below pass are
        // the possible mask and topology masks, never this mask.
        apply(unsafe { Cpumask::as_mut_ref(self.raw()) });
    }

    /// C `mask = CPU_MASK_NONE`.
    pub(crate) fn clear(self) {
        // SAFETY: As in `with`; the store writes the whole mask, as the C assignment does.
        unsafe { self.raw().write(EMPTY) };
    }

    /// C `cpumask_copy(&mask, cpu_possible_mask)`.
    pub(crate) fn copy_possible(self) {
        self.with(|mask| cpumask::possible().copy(mask));
    }

    /// C `cpumask_or(&mask, &mask, &cpu_array[0][index])`; no change for a cluster that does
    /// not exist, which C reads past the row.
    pub(crate) fn add_cluster(self, topology: &Topology, index: i32) {
        if let Some(cluster) = topology.cluster(index) {
            self.with(|mask| mask.or_with(cluster));
        }
    }

    /// C `cpumask_andnot(&mask, cpu_possible_mask, &cpu_array[0][index])`; no change for a
    /// cluster that does not exist, which C reads past the row.
    pub(crate) fn possible_without_cluster(self, topology: &Topology, index: i32) {
        if let Some(cluster) = topology.cluster(index) {
            self.with(|mask| {
                mask.andnot(cpumask::possible(), cluster);
            });
        }
    }
}

/// Proof that WALT has finished parsing the topology: `cpu_array` is built for
/// `num_sched_clusters` clusters, or the topology was invalid and the count is back to 0; neither
/// changes any more.
pub(crate) struct Topology(());

impl Topology {
    /// # Safety
    /// WALT's topology parsing (C `walt_update_cluster_topology()`) has returned on this thread
    /// or before a barrier that this thread passed.
    unsafe fn new() -> Self {
        Self(())
    }

    /// C `num_sched_clusters`.
    pub(crate) fn clusters(&self) -> i32 {
        // SAFETY: The count was set when the topology was parsed and stays.
        unsafe { addr_of!(c::num_sched_clusters).read() }
    }

    /// `&cpu_array[0][index]`; `None` past the cluster count (C reads past the row there).
    pub(crate) fn cluster(&self, index: i32) -> Option<&'static Cpumask> {
        if index < 0 || index >= self.clusters() {
            return None;
        }
        // SAFETY: The built table's first row holds num_sched_clusters masks, which WALT
        // keeps; the index is within the row.
        Some(unsafe {
            let row = addr_of!(c::cpu_array).read().read();
            Cpumask::as_ref(row.add(index as usize))
        })
    }
}

#[no_mangle]
#[link_section = ".data..read_mostly"]
static mut soc_flags: c_ulong = 0;

#[no_mangle]
#[link_section = ".bss"]
static mut trailblazer_floor_freq: [u32; CLUSTERS] = [0; CLUSTERS];

#[no_mangle]
#[link_section = ".bss"]
static mut asym_cap_sibling_cpus: bindings::cpumask = EMPTY;

#[no_mangle]
#[link_section = ".bss"]
static mut pipeline_sync_cpus: bindings::cpumask = EMPTY;

#[no_mangle]
#[link_section = ".bss"]
static mut storage_boost_cpus: bindings::cpumask = EMPTY;

#[no_mangle]
#[link_section = ".bss"]
static mut oscillate_period_ns: i32 = 0;

#[no_mangle]
#[link_section = ".bss"]
static mut soc_sched_lib_name_capacity: i32 = 0;

#[no_mangle]
#[link_section = ".bss"]
static mut soc_cluster_freq_table_size: [u32; CLUSTERS] = [0; CLUSTERS];

#[no_mangle]
#[link_section = ".bss"]
static mut soc_cluster_freq_table: [[u32; TABLE_ENTRIES]; CLUSTERS] =
    [[0; TABLE_ENTRIES]; CLUSTERS];

#[no_mangle]
#[link_section = ".bss"]
static mut demand_scaling_factor: u32 = 0;

#[no_mangle]
#[link_section = ".bss"]
static mut min_demand_for_activity_cnt: u32 = 0;

scalars! {
    soc_features: c_ulong = soc_flags;
    oscillate_period: i32 = oscillate_period_ns;
    lib_name_capacity: i32 = soc_sched_lib_name_capacity;
    demand_scaling: u32 = demand_scaling_factor;
    min_demand_for_activity: u32 = min_demand_for_activity_cnt;
    sysctl_sched_group_upmigrate_pct: u32 = c::sysctl_sched_group_upmigrate_pct;
    sysctl_sched_group_downmigrate_pct: u32 = c::sysctl_sched_group_downmigrate_pct;
    sysctl_sched_task_unfilter_period: u32 = c::sysctl_sched_task_unfilter_period;
    sysctl_sched_window_stats_policy: u32 = c::sysctl_sched_window_stats_policy;
    sysctl_sched_ravg_window_nr_ticks: u32 = c::sysctl_sched_ravg_window_nr_ticks;
    sched_load_granule: u32 = c::sched_load_granule;
    sysctl_sched_coloc_busy_hyst_enable_cpus: u32 = c::sysctl_sched_coloc_busy_hyst_enable_cpus;
    sysctl_sched_util_busy_hyst_enable_cpus: u32 = c::sysctl_sched_util_busy_hyst_enable_cpus;
    sysctl_sched_coloc_busy_hyst_max_ms: u32 = c::sysctl_sched_coloc_busy_hyst_max_ms;
    sched_ravg_window: u32 = c::sched_ravg_window;
    sysctl_sched_min_task_util_for_boost: u32 = c::sysctl_sched_min_task_util_for_boost;
    sysctl_sched_min_task_util_for_uclamp: u32 = c::sysctl_sched_min_task_util_for_uclamp;
    sysctl_sched_min_task_util_for_colocation: u32 = c::sysctl_sched_min_task_util_for_colocation;
    sysctl_sched_many_wakeup_threshold: u32 = c::sysctl_sched_many_wakeup_threshold;
    sysctl_walt_rtg_cfs_boost_prio: u32 = c::sysctl_walt_rtg_cfs_boost_prio;
    sysctl_sched_sync_hint_enable: u32 = c::sysctl_sched_sync_hint_enable;
    sysctl_panic_on_walt_bug: u32 = c::sysctl_panic_on_walt_bug;
    sysctl_sched_skip_sp_newly_idle_lb: u32 = c::sysctl_sched_skip_sp_newly_idle_lb;
    sysctl_sched_hyst_min_coloc_ns: u32 = c::sysctl_sched_hyst_min_coloc_ns;
    sysctl_sched_idle_enough: u32 = c::sysctl_sched_idle_enough;
    sysctl_sched_cluster_util_thres_pct: u32 = c::sysctl_sched_cluster_util_thres_pct;
    sysctl_em_inflate_pct: u32 = c::sysctl_em_inflate_pct;
    sysctl_em_inflate_thres: u32 = c::sysctl_em_inflate_thres;
    sysctl_max_freq_partial_halt: u32 = c::sysctl_max_freq_partial_halt;
    sysctl_topapp_weight_pct: u32 = c::sysctl_topapp_weight_pct;
    pipeline_swap_util_th: u32 = c::pipeline_swap_util_th;
    sysctl_sched_suppress_region2: u32 = c::sysctl_sched_suppress_region2;
    sysctl_walt_features: u32 = c::sysctl_walt_features;
}

arrays! {
    trailblazer_floors: [u32; CLUSTERS] = trailblazer_floor_freq;
    table_sizes: [u32; CLUSTERS] = soc_cluster_freq_table_size;
    tables: [[u32; TABLE_ENTRIES]; CLUSTERS] = soc_cluster_freq_table;
    sysctl_sched_capacity_margin_up_pct: [u32; MARGIN_LEVELS] =
        c::sysctl_sched_capacity_margin_up_pct;
    sysctl_sched_capacity_margin_dn_pct: [u32; MARGIN_LEVELS] =
        c::sysctl_sched_capacity_margin_dn_pct;
    sysctl_sched_early_up: [u32; MARGIN_LEVELS] = c::sysctl_sched_early_up;
    sysctl_sched_early_down: [u32; MARGIN_LEVELS] = c::sysctl_sched_early_down;
    sysctl_sched_coloc_busy_hyst_cpu: [u32; CPUS] = c::sysctl_sched_coloc_busy_hyst_cpu;
    sysctl_sched_coloc_busy_hyst_cpu_busy_pct: [u32; CPUS] =
        c::sysctl_sched_coloc_busy_hyst_cpu_busy_pct;
    sysctl_sched_util_busy_hyst_cpu: [u32; CPUS] = c::sysctl_sched_util_busy_hyst_cpu;
    sysctl_sched_util_busy_hyst_cpu_util: [u32; CPUS] = c::sysctl_sched_util_busy_hyst_cpu_util;
    sysctl_freq_cap: [u32; CLUSTERS] = c::sysctl_freq_cap;
    high_perf_cluster_freq_cap: [u32; CLUSTERS] = c::high_perf_cluster_freq_cap;
    sysctl_sched_idle_enough_clust: [u32; CLUSTERS] = c::sysctl_sched_idle_enough_clust;
    sysctl_sched_cluster_util_thres_pct_clust: [u32; CLUSTERS] =
        c::sysctl_sched_cluster_util_thres_pct_clust;
    load_sync_util_thres: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_util_thres;
    load_sync_low_pct: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_low_pct;
    load_sync_high_pct: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_high_pct;
    load_sync_util_thres_60fps: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_util_thres_60fps;
    load_sync_low_pct_60fps: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_low_pct_60fps;
    load_sync_high_pct_60fps: [[u32; CLUSTERS]; CLUSTERS] = c::load_sync_high_pct_60fps;
    freq_cap: [[u32; CLUSTERS]; FREQ_CAPS] = c::freq_cap;
    sysctl_sched_lrpb_active_ms: [u32; BUSY_THRESHOLDS] = c::sysctl_sched_lrpb_active_ms;
    sysctl_cluster01_load_sync: [u32; LOAD_SYNC_SETTINGS] = c::sysctl_cluster01_load_sync;
    sysctl_cluster10_load_sync: [u32; LOAD_SYNC_SETTINGS] = c::sysctl_cluster10_load_sync;
    sysctl_cluster01_load_sync_60fps: [u32; LOAD_SYNC_SETTINGS] =
        c::sysctl_cluster01_load_sync_60fps;
    sysctl_cluster10_load_sync_60fps: [u32; LOAD_SYNC_SETTINGS] =
        c::sysctl_cluster10_load_sync_60fps;
}

/// The SoC name that selects the configuration, `None` for the defaults (C
/// `socinfo_get_id_string()` in a module, `walt_builtin_soc_name()` built in).
pub(crate) fn soc_name() -> Option<&'static CStr> {
    // SAFETY: The helper takes no arguments; WALT's initialization calls it in process context.
    let name = unsafe { c::walt_config_soc_name() };
    if name.is_null() {
        return None;
    }
    // SAFETY: A name is a terminated string of the socinfo module, which WALT depends on, or,
    // built in, of the permanent walt_socs table.
    Some(unsafe { CStr::from_ptr(name.cast()) })
}

/// C `walt_oem_reset_policy()`.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_reset_policy() {
    // SAFETY: The OEM hook resets its policy state in WALT's initialization, as C called it.
    unsafe { c::walt_config_oem_reset_policy() };
}

/// C `smart_freq_legacy_reason_hyst_ms[reason][cpu] = ms`. C does not bound `cpu` by a row: a
/// CPU at or above `WALT_NR_CPUS` lands in a later row, as in C, and past the array not at all.
pub(crate) fn set_legacy_hyst(reason: usize, cpu: u32, ms: u8) {
    let index = reason.wrapping_mul(CPUS).wrapping_add(cpu as usize);
    if index >= LEGACY_REASONS * CPUS {
        return;
    }
    // SAFETY: The index is within the permanent array, which the configuration writes in WALT's
    // initialization before the scheduler hooks read it.
    unsafe {
        addr_of_mut!(c::smart_freq_legacy_reason_hyst_ms)
            .cast::<u8>()
            .add(index)
            .write(ms)
    };
}

/// C `memset()` of `soc_cluster_freq_table_size` and `soc_cluster_freq_table` to 0.
pub(crate) fn clear_freq_tables() {
    // SAFETY: Both arrays are permanent; the configuration writes them in WALT's initialization
    // before anything reads them.
    unsafe {
        addr_of_mut!(soc_cluster_freq_table_size).write_bytes(0, 1);
        addr_of_mut!(soc_cluster_freq_table).write_bytes(0, 1);
    }
}

/// Sets the tunables to their defaults and to those of the SoC (C `void walt_config(void)`).
#[no_mangle]
extern "C" fn walt_config() {
    // SAFETY: WALT's initialization calls this after it parsed the topology, on the same thread.
    let topology = unsafe { Topology::new() };
    crate::config::configure(&topology);
}

/// Installs the capacity tables of the SoC (C `void early_walt_config(void)`).
#[no_mangle]
extern "C" fn early_walt_config() {
    crate::config::configure_early();
}

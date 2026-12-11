// SPDX-License-Identifier: GPL-2.0-only

//! Sets WALT's tunables to their defaults and to the settings of the SoC that it runs on.
#![deny(unsafe_code)]

use lunar::{
    cpumask,
    ffi::c_ulong, //
};

use crate::ffi::config::{
    self as platform,
    Mask,
    Topology,
    BOOST_TO_NEXT_CLUSTER,
    CLUSTERS,
    CLUSTER_UTIL_THRES_PCT,
    COLOCATION_PLACEMENT_BOOST,
    CONSERVATIVE_BOOST_FG,
    CONSERVATIVE_BOOST_TOPAPP,
    CPUS,
    FEAT_SYNC_FREQ_CAP,
    FEAT_TOPAPP_BASED_HISPEED,
    FEAT_TRAILBLAZER,
    FREQ_CAPS,
    FREQ_MAX,
    FT_BOOST_TO_ALL,
    IDLE_ENOUGH,
    LEGACY_REASONS,
    LOAD_GRANULE,
    MANY_WAKEUP,
    MARGIN_LEVELS,
    PANIC_ON_BUG,
    PER_TASK_BOOST_ON_MID,
    PIPELINE_60FPS,
    PIPELINE_SWAPPING,
    RAVG_WINDOW,
    SILVER_RT_SPREAD,
    SINGLE_THREAD_PIPELINE_PINNING,
    STATS_MAX_RECENT_AVG,
    SW_CYCLE_COUNTER,
    THERMAL_HALT_LOW_FREQ,
    UCLAMP_BOOSTED,
    WINDOW_TICKS, //
};

use policy::Soc;

mod policy;

const PIPELINE_BUSY_THRESH_8MS_WINDOW: u32 = 7;
const PIPELINE_BUSY_THRESH_12MS_WINDOW: u32 = 11;
const PIPELINE_BUSY_THRESH_16MS_WINDOW: u32 = 15;

/// C `BIT(12)` of `soc_flags`: the fit check for low-priority related thread groups.
const LOW_PRIO_RTG_FIT: c_ulong = 1 << 12;

/// C `soc_feat_set(bits)`.
fn soc_feat_set(bits: c_ulong) {
    let flags = platform::soc_features();
    flags.set(flags.get() | bits);
}

/// C `soc_feat_unset(bits)`.
fn soc_feat_unset(bits: c_ulong) {
    let flags = platform::soc_features();
    flags.set(flags.get() & !bits);
}

/// C `sysctl_walt_features |= bits`.
fn walt_feat_set(bits: u32) {
    let features = platform::sysctl_walt_features();
    features.set(features.get() | bits);
}

fn defaults() {
    platform::sysctl_sched_group_upmigrate_pct().set(100);
    platform::sysctl_sched_group_downmigrate_pct().set(95);
    platform::sysctl_sched_task_unfilter_period().set(100000000);
    platform::sysctl_sched_window_stats_policy().set(STATS_MAX_RECENT_AVG);
    platform::sysctl_sched_ravg_window_nr_ticks().set(WINDOW_TICKS);
    platform::sched_load_granule().set(LOAD_GRANULE);
    platform::sysctl_sched_coloc_busy_hyst_enable_cpus().set(112);
    platform::sysctl_sched_util_busy_hyst_enable_cpus().set(255);
    platform::sysctl_sched_coloc_busy_hyst_max_ms().set(5000);
    platform::sched_ravg_window().set(RAVG_WINDOW);
    #[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
    platform::oem_reset_policy();
    platform::sysctl_sched_min_task_util_for_boost().set(51);
    platform::sysctl_sched_min_task_util_for_uclamp().set(51);
    platform::sysctl_sched_min_task_util_for_colocation().set(35);
    platform::sysctl_sched_many_wakeup_threshold().set(MANY_WAKEUP);
    // Disabled by default.
    platform::sysctl_walt_rtg_cfs_boost_prio().set(99);
    platform::sysctl_sched_sync_hint_enable().set(1);
    platform::sysctl_panic_on_walt_bug().set(PANIC_ON_BUG);
    platform::sysctl_sched_skip_sp_newly_idle_lb().set(1);
    platform::sysctl_sched_hyst_min_coloc_ns().set(80000000);
    platform::sysctl_sched_idle_enough().set(IDLE_ENOUGH);
    platform::sysctl_sched_cluster_util_thres_pct().set(CLUSTER_UTIL_THRES_PCT);
    platform::sysctl_em_inflate_pct().set(100);
    platform::sysctl_em_inflate_thres().set(1024);
    platform::sysctl_max_freq_partial_halt().set(FREQ_MAX);
    platform::sysctl_topapp_weight_pct().set(100);
    Mask::AsymCapSibling.clear();
    Mask::StorageBoost.clear();

    // Pipeline defaults.
    Mask::PipelineSync.clear();
    platform::demand_scaling().set(100);
    platform::min_demand_for_activity().set(50);

    for cpu in cpumask::possible().iter() {
        for reason in 0..LEGACY_REASONS {
            let ms = if reason != 0 { 4 } else { 0 };
            platform::set_legacy_hyst(reason, cpu.as_u32(), ms);
        }
    }

    let margin_up = platform::sysctl_sched_capacity_margin_up_pct();
    let margin_dn = platform::sysctl_sched_capacity_margin_dn_pct();
    let early_up = platform::sysctl_sched_early_up();
    let early_down = platform::sysctl_sched_early_down();
    for level in 0..MARGIN_LEVELS {
        // About 5% and 15% margins.
        margin_up.at(level).set(95);
        margin_dn.at(level).set(85);
        early_up.at(level).set(1077);
        early_down.at(level).set(1204);
    }

    let coloc_hyst = platform::sysctl_sched_coloc_busy_hyst_cpu();
    let coloc_busy_pct = platform::sysctl_sched_coloc_busy_hyst_cpu_busy_pct();
    let util_hyst = platform::sysctl_sched_util_busy_hyst_cpu();
    let util_hyst_util = platform::sysctl_sched_util_busy_hyst_cpu_util();
    for cpu in 0..CPUS {
        coloc_hyst.at(cpu).set(39000000);
        coloc_busy_pct.at(cpu).set(10);
        util_hyst.at(cpu).set(5000000);
        util_hyst_util.at(cpu).set(15);
    }

    let sysctl_freq_cap = platform::sysctl_freq_cap();
    let high_perf_cap = platform::high_perf_cluster_freq_cap();
    let idle_enough = platform::sysctl_sched_idle_enough_clust();
    let util_thres_pct = platform::sysctl_sched_cluster_util_thres_pct_clust();
    let floors = platform::trailblazer_floors();
    let sync_thres = platform::load_sync_util_thres();
    let sync_low = platform::load_sync_low_pct();
    let sync_high = platform::load_sync_high_pct();
    for cluster in 0..CLUSTERS {
        sysctl_freq_cap.at(cluster).set(FREQ_MAX);
        high_perf_cap.at(cluster).set(FREQ_MAX);
        idle_enough.at(cluster).set(IDLE_ENOUGH);
        util_thres_pct.at(cluster).set(CLUSTER_UTIL_THRES_PCT);
        floors.at(cluster).set(0);
        for other in 0..CLUSTERS {
            sync_thres.row(cluster).at(other).set(0);
            sync_low.row(cluster).at(other).set(0);
            sync_high.row(cluster).at(other).set(0);
        }
    }

    let freq_cap = platform::freq_cap();
    for cap in 0..FREQ_CAPS {
        for cluster in 0..CLUSTERS {
            freq_cap.row(cap).at(cluster).set(FREQ_MAX);
        }
    }

    let busy = platform::sysctl_sched_lrpb_active_ms();
    busy.at(0).set(PIPELINE_BUSY_THRESH_8MS_WINDOW);
    busy.at(1).set(PIPELINE_BUSY_THRESH_12MS_WINDOW);
    busy.at(2).set(PIPELINE_BUSY_THRESH_16MS_WINDOW);
    soc_feat_set(CONSERVATIVE_BOOST_TOPAPP);
    soc_feat_set(CONSERVATIVE_BOOST_FG);
    soc_feat_set(UCLAMP_BOOSTED);
    soc_feat_set(PER_TASK_BOOST_ON_MID);
    soc_feat_set(COLOCATION_PLACEMENT_BOOST);
    soc_feat_set(PIPELINE_SWAPPING);
    soc_feat_set(THERMAL_HALT_LOW_FREQ);

    platform::pipeline_swap_util_th().set(0);
}

/// The legacy smart freq hysteresis of SUN and MALABAR.
fn legacy_hyst_bias(topology: &Topology) {
    // CPU0 needs a 9 ms bias for all legacy smart freq reasons.
    for reason in 1..LEGACY_REASONS {
        platform::set_legacy_hyst(reason, 0, 9);
    }
    // The cluster count is 1 to 4 once WALT has built cpu_array, so the last cluster exists.
    if let Some(largest) = topology.cluster(topology.clusters().wrapping_sub(1)) {
        for cpu in largest.iter() {
            for reason in 1..LEGACY_REASONS {
                platform::set_legacy_hyst(reason, cpu.as_u32(), 2);
            }
        }
    }
    for cpu in cpumask::possible().iter() {
        platform::set_legacy_hyst(PIPELINE_60FPS, cpu.as_u32(), 1);
    }
}

/// Makes Golds and Primes candidates for load sync under the pipeline use case.
fn gold_prime_sync(topology: &Topology) {
    // A single CPU may be absent. As Prime is the only cluster with only one CPU, require all
    // four clusters.
    if topology.clusters() == 4 {
        Mask::PipelineSync.add_cluster(topology, 2);
        Mask::PipelineSync.add_cluster(topology, 3);
    }
}

fn sun(topology: &Topology, alor: bool) {
    platform::sysctl_sched_suppress_region2().set(1);
    soc_feat_unset(CONSERVATIVE_BOOST_TOPAPP);
    soc_feat_unset(CONSERVATIVE_BOOST_FG);
    soc_feat_unset(UCLAMP_BOOSTED);
    soc_feat_unset(PER_TASK_BOOST_ON_MID);
    platform::trailblazer_floors().at(0).set(2500000);
    walt_feat_set(FEAT_TRAILBLAZER);
    walt_feat_set(FEAT_SYNC_FREQ_CAP);
    walt_feat_set(FEAT_TOPAPP_BASED_HISPEED);
    soc_feat_unset(COLOCATION_PLACEMENT_BOOST);
    soc_feat_set(FT_BOOST_TO_ALL);
    platform::oscillate_period().set(8000000);
    // Gold and Prime.
    Mask::PipelineSync.copy_possible();
    Mask::StorageBoost.copy_possible();
    platform::lib_name_capacity().set(2);
    soc_feat_unset(PIPELINE_SWAPPING);
    platform::pipeline_swap_util_th().set(50);

    let sync01 = platform::sysctl_cluster01_load_sync();
    let sync10 = platform::sysctl_cluster10_load_sync();
    sync01.at(0).set(350);
    sync01.at(1).set(100);
    sync01.at(2).set(100);
    sync10.at(0).set(512);
    sync10.at(1).set(90);
    sync10.at(2).set(90);
    let thres = platform::load_sync_util_thres();
    let low = platform::load_sync_low_pct();
    let high = platform::load_sync_high_pct();
    thres.row(0).at(1).set(sync01.at(0).get());
    low.row(0).at(1).set(sync01.at(1).get());
    high.row(0).at(1).set(sync01.at(2).get());
    thres.row(1).at(0).set(sync10.at(0).get());
    low.row(1).at(0).set(sync10.at(1).get());
    high.row(1).at(0).set(sync10.at(2).get());

    let sync01 = platform::sysctl_cluster01_load_sync_60fps();
    let sync10 = platform::sysctl_cluster10_load_sync_60fps();
    sync01.at(0).set(400);
    sync01.at(1).set(60);
    sync01.at(2).set(100);
    sync10.at(0).set(500);
    sync10.at(1).set(70);
    sync10.at(2).set(90);
    let thres = platform::load_sync_util_thres_60fps();
    let low = platform::load_sync_low_pct_60fps();
    let high = platform::load_sync_high_pct_60fps();
    thres.row(0).at(1).set(sync01.at(0).get());
    low.row(0).at(1).set(sync01.at(1).get());
    high.row(0).at(1).set(sync01.at(2).get());
    thres.row(1).at(0).set(sync10.at(0).get());
    low.row(1).at(0).set(sync10.at(1).get());
    high.row(1).at(0).set(sync10.at(2).get());

    legacy_hyst_bias(topology);
    soc_feat_unset(THERMAL_HALT_LOW_FREQ);
    if !alor {
        platform::demand_scaling().set(70);
    }
    // Enable the fit check for low-priority related thread groups.
    if alor {
        soc_feat_set(LOW_PRIO_RTG_FIT);
    }
}

fn pineapple(topology: &Topology) {
    soc_feat_set(SILVER_RT_SPREAD);
    soc_feat_set(BOOST_TO_NEXT_CLUSTER);

    // Titanium and Gold.
    Mask::AsymCapSibling.add_cluster(topology, 1);
    Mask::AsymCapSibling.add_cluster(topology, 2);

    // Titanium, Gold and Prime.
    Mask::StorageBoost.possible_without_cluster(topology, 0);

    gold_prime_sync(topology);
}

fn tuna(topology: &Topology) {
    soc_feat_set(SILVER_RT_SPREAD);
    soc_feat_set(BOOST_TO_NEXT_CLUSTER);
    soc_feat_set(SINGLE_THREAD_PIPELINE_PINNING);
    platform::lib_name_capacity().set(2);
    gold_prime_sync(topology);
    platform::pipeline_swap_util_th().set(100);

    // Trailblazer settings.
    let floors = platform::trailblazer_floors();
    floors.at(0).set(1000000);
    floors.at(1).set(1000000);
    floors.at(2).set(1000000);
    walt_feat_set(FEAT_TRAILBLAZER);
    walt_feat_set(FEAT_SYNC_FREQ_CAP);

    // Do not put the whole cluster at Fmin during thermal halt condition.
    soc_feat_unset(THERMAL_HALT_LOW_FREQ);

    platform::sysctl_sched_suppress_region2().set(1);
}

/// KERA and CHORA, which differ in the library name capacity only.
fn kera(lib_name_capacity: i32) {
    platform::lib_name_capacity().set(lib_name_capacity);

    // Trailblazer settings.
    let floors = platform::trailblazer_floors();
    floors.at(0).set(1000000);
    floors.at(1).set(1000000);
    walt_feat_set(FEAT_TRAILBLAZER);
    platform::pipeline_swap_util_th().set(100);
    walt_feat_set(FEAT_SYNC_FREQ_CAP);

    // Do not put the whole cluster at Fmin during thermal halt condition.
    soc_feat_unset(THERMAL_HALT_LOW_FREQ);
}

fn malabar(topology: &Topology) {
    // Keep the pipeline synchronization mask at its initial value.
    soc_feat_unset(CONSERVATIVE_BOOST_TOPAPP);
    soc_feat_unset(CONSERVATIVE_BOOST_FG);
    soc_feat_unset(UCLAMP_BOOSTED);
    soc_feat_unset(PER_TASK_BOOST_ON_MID);
    platform::trailblazer_floors().at(0).set(1000000);
    walt_feat_set(FEAT_TRAILBLAZER);
    walt_feat_set(FEAT_SYNC_FREQ_CAP);
    walt_feat_set(FEAT_TOPAPP_BASED_HISPEED);
    soc_feat_unset(COLOCATION_PLACEMENT_BOOST);
    soc_feat_set(FT_BOOST_TO_ALL);
    Mask::StorageBoost.copy_possible();
    platform::lib_name_capacity().set(2);
    soc_feat_unset(PIPELINE_SWAPPING);
    platform::pipeline_swap_util_th().set(50);
    legacy_hyst_bias(topology);
    soc_feat_unset(THERMAL_HALT_LOW_FREQ);
}

fn x1e80100() {
    let floors = platform::trailblazer_floors();
    floors.at(0).set(2500000);
    floors.at(1).set(2500000);
    walt_feat_set(FEAT_TRAILBLAZER);
    soc_feat_set(SW_CYCLE_COUNTER);
}

fn seraph() {
    soc_feat_unset(CONSERVATIVE_BOOST_TOPAPP);
    soc_feat_unset(CONSERVATIVE_BOOST_FG);
    soc_feat_unset(UCLAMP_BOOSTED);
    soc_feat_unset(PER_TASK_BOOST_ON_MID);
    soc_feat_unset(COLOCATION_PLACEMENT_BOOST);
    soc_feat_set(FT_BOOST_TO_ALL);
    walt_feat_set(FEAT_TOPAPP_BASED_HISPEED);
    walt_feat_set(FEAT_SYNC_FREQ_CAP);
    Mask::StorageBoost.copy_possible();
    platform::lib_name_capacity().set(4);
    soc_feat_unset(THERMAL_HALT_LOW_FREQ);
}

/// Sets the tunables to their defaults, then to the settings of the SoC (C `walt_config()`).
pub(crate) fn configure(topology: &Topology) {
    let name = platform::soc_name();

    defaults();

    // Initialize the smart freq configuration.
    crate::smart_freq::configure(name);
    // Keep the defaults when socinfo is not available.
    let Some(name) = name else {
        return;
    };

    match Soc::of(name.to_bytes()) {
        Some(Soc::Sun { alor }) => sun(topology, alor),
        Some(Soc::Pineapple) => pineapple(topology),
        Some(Soc::Tuna) => tuna(topology),
        Some(Soc::Kera) => kera(3),
        Some(Soc::Chora) => kera(4),
        Some(Soc::Malabar) => malabar(topology),
        Some(Soc::Vienna) => soc_feat_unset(THERMAL_HALT_LOW_FREQ),
        Some(Soc::X1e80100) => x1e80100(),
        Some(Soc::Seraph) => seraph(),
        None => {}
    }
}

/// Installs the capacity tables of the SoC (C `early_walt_config()`).
pub(crate) fn configure_early() {
    // Keep the initial tables while the SoC provider is unavailable.
    let Some(name) = platform::soc_name() else {
        return;
    };

    platform::clear_freq_tables();
    let Some(tables) = policy::freq_tables(name.to_bytes()) else {
        return;
    };
    let sizes = platform::table_sizes();
    for (cluster, entries) in tables.iter().enumerate() {
        sizes.at(cluster).set(entries.len() as u32);
    }
    for (cluster, entries) in tables.iter().enumerate() {
        let row = platform::tables().row(cluster);
        for (index, &capacity) in entries.iter().enumerate() {
            row.at(index).set(capacity);
        }
    }
}

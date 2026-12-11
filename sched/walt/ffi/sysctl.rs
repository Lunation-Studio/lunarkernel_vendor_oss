// SPDX-License-Identifier: GPL-2.0-only

//! WALT sysctl descriptors and C-visible storage.

use core::ptr::{
    addr_of,
    null_mut, //
};

use lunar::bindings::{
    self,
    ctl_table,
    task_struct, //
};

use lunar::ffi::{
    c_char,
    c_ulong,
    c_void, //
};

use lunar::sysctl::{
    Bound,
    Entry,
    Registration,
    Table, //
};

use lunar::{
    error::Result, //
};

pub(crate) use files::*;

use super::{
    fixup,
    generated as c, //
};

use c::{
    freq_caps_MAX_FREQ_CAP as MAX_FREQ_CAP,
    sched_cgroup_type_ANDROID_CGROUPS as ANDROID_CGROUPS,
    smart_freq_ipc_reason_SMART_FMAX_IPC_MAX as SMART_FMAX_IPC_MAX,
    smart_freq_legacy_reason_LEGACY_SMART_FREQ as LEGACY_SMART_FREQ,
    LIB_PATH_LENGTH,
    MAX_CLUSTERS,
    MAX_MARGIN_LEVELS,
    MAX_NR_PIPELINE as MAX_PIPELINE_TASKS,
    NUM_LOAD_SYNC_SETTINGS,
    NUM_PIPELINE_BUSY_THRES,
    NUM_UPDOWN_SETTINGS,
    WALT_NR_CPUS, //
};

mod files;

macro_rules! storage {
    ($section:literal, $($name:ident: $type:ty = $value:expr;)*) => {
        $(
            #[no_mangle]
            #[link_section = $section]
            static mut $name: $type = $value;
        )*
    };
}

storage!(".bss",
    sysctl_sched_topapp_updownmigrate_0: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_topapp_updownmigrate_1: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_topapp_updownmigrate_2: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_foreground_updownmigrate_0: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_foreground_updownmigrate_1: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_foreground_updownmigrate_2: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_background_updownmigrate_0: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_background_updownmigrate_1: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_background_updownmigrate_2: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_other_cgroup_updownmigrate_0: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_other_cgroup_updownmigrate_1: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    sysctl_sched_other_cgroup_updownmigrate_2: [u32; NUM_UPDOWN_SETTINGS as usize] = [0; NUM_UPDOWN_SETTINGS as usize];
    use_cgroup_margin: u32 = 0;
    sysctl_sched_capacity_margin_up_pct: [u32; MAX_MARGIN_LEVELS as usize] = [0; MAX_MARGIN_LEVELS as usize];
    sysctl_sched_capacity_margin_dn_pct: [u32; MAX_MARGIN_LEVELS as usize] = [0; MAX_MARGIN_LEVELS as usize];
    sysctl_sched_busy_hyst_enable_cpus: u32 = 0;
    sysctl_sched_busy_hyst: u32 = 0;
    sysctl_sched_coloc_busy_hyst_enable_cpus: u32 = 0;
    sysctl_sched_coloc_busy_hyst_cpu: [u32; WALT_NR_CPUS as usize] = [0; WALT_NR_CPUS as usize];
    sysctl_sched_coloc_busy_hyst_max_ms: u32 = 0;
    sysctl_sched_coloc_busy_hyst_cpu_busy_pct: [u32; WALT_NR_CPUS as usize] = [0; WALT_NR_CPUS as usize];
    sysctl_sched_util_busy_hyst_enable_cpus: u32 = 0;
    sysctl_sched_util_busy_hyst_cpu: [u32; WALT_NR_CPUS as usize] = [0; WALT_NR_CPUS as usize];
    sysctl_sched_util_busy_hyst_cpu_util: [u32; WALT_NR_CPUS as usize] = [0; WALT_NR_CPUS as usize];
    sysctl_sched_boost: u32 = 0;
    sysctl_sched_wake_up_idle: [u32; 2] = [0; 2];
    sysctl_sched_freq_cam_cpu02_pressure_enable: i32 = 0;
    sysctl_sched_early_up: [u32; MAX_MARGIN_LEVELS as usize] = [0; MAX_MARGIN_LEVELS as usize];
    sysctl_sched_early_down: [u32; MAX_MARGIN_LEVELS as usize] = [0; MAX_MARGIN_LEVELS as usize];
    sysctl_sched_ravg_window_nr_ticks: u32 = 0;
    sysctl_sched_walt_rotate_big_tasks: u32 = 0;
    sysctl_sched_task_unfilter_period: u32 = 0;
    sysctl_walt_low_latency_task_threshold: u32 = 0;
    sysctl_sched_conservative_pl: u32 = 0;
    sysctl_sched_min_task_util_for_boost: u32 = 0;
    sysctl_sched_min_task_util_for_uclamp: u32 = 0;
    sysctl_sched_min_task_util_for_colocation: u32 = 0;
    sysctl_sched_many_wakeup_threshold: u32 = 0;
    sysctl_walt_rtg_cfs_boost_prio: u32 = 0;
    sysctl_sched_sync_hint_enable: u32 = 0;
    sysctl_panic_on_walt_bug: u32 = 0;
    sysctl_sched_suppress_region2: u32 = 0;
    sysctl_sched_skip_sp_newly_idle_lb: u32 = 0;
    sysctl_sched_hyst_min_coloc_ns: u32 = 0;
    sysctl_sched_asymcap_boost: u32 = 0;
    sysctl_sched_long_running_rt_task_ms: u32 = 0;
    sysctl_sched_idle_enough: u32 = 0;
    sysctl_sched_cluster_util_thres_pct: u32 = 0;
    sysctl_sched_idle_enough_clust: [u32; MAX_CLUSTERS as usize] = [0; MAX_CLUSTERS as usize];
    sysctl_sched_cluster_util_thres_pct_clust: [u32; MAX_CLUSTERS as usize] = [0; MAX_CLUSTERS as usize];
    sysctl_ed_boost_pct: u32 = 0;
    sysctl_em_inflate_pct: u32 = 0;
    sysctl_em_inflate_thres: u32 = 0;
    sysctl_sched_heavy_nr: u32 = 0;
    sysctl_max_freq_partial_halt: u32 = 0;
    sysctl_freq_cap: [u32; MAX_CLUSTERS as usize] = [0; MAX_CLUSTERS as usize];
    sysctl_sched_sbt_pause_cpus: u32 = 0;
    sysctl_sched_sbt_delay_windows: u32 = 0;
    high_perf_cluster_freq_cap: [u32; MAX_CLUSTERS as usize] = [0; MAX_CLUSTERS as usize];
    sysctl_sched_pipeline_cpus: u32 = 0;
    freq_cap: [[u32; MAX_CLUSTERS as usize]; MAX_FREQ_CAP as usize] = [[0; MAX_CLUSTERS as usize]; MAX_FREQ_CAP as usize];
    sysctl_sched_pipeline_special: u32 = 0;
    sysctl_sched_pipeline_util_thres: u32 = 0;
    sysctl_ipc_freq_levels_cluster0: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_freq_levels_cluster1: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_freq_levels_cluster2: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_freq_levels_cluster3: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_levels_cluster0: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_levels_cluster1: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_levels_cluster2: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_ipc_levels_cluster3: [u32; SMART_FMAX_IPC_MAX as usize] = [0; SMART_FMAX_IPC_MAX as usize];
    sysctl_legacy_freq_levels_cluster0: [u32; LEGACY_SMART_FREQ as usize*2] = [0; LEGACY_SMART_FREQ as usize*2];
    sysctl_legacy_freq_levels_cluster1: [u32; LEGACY_SMART_FREQ as usize*2] = [0; LEGACY_SMART_FREQ as usize*2];
    sysctl_legacy_freq_levels_cluster2: [u32; LEGACY_SMART_FREQ as usize*2] = [0; LEGACY_SMART_FREQ as usize*2];
    sysctl_legacy_freq_levels_cluster3: [u32; LEGACY_SMART_FREQ as usize*2] = [0; LEGACY_SMART_FREQ as usize*2];
    sysctl_sched_walt_core_util: [u32; WALT_NR_CPUS as usize] = [0; WALT_NR_CPUS as usize];
    sysctl_pipeline_busy_boost_pct: u32 = 0;
    sysctl_sched_lrpb_active_ms: [u32; NUM_PIPELINE_BUSY_THRES as usize] = [0; NUM_PIPELINE_BUSY_THRES as usize];
    sysctl_cluster01_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster01_load_sync_60fps: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster02_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster03_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster10_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster10_load_sync_60fps: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster12_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster13_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster20_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster21_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster23_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster30_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster31_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    sysctl_cluster32_load_sync: [u32; NUM_LOAD_SYNC_SETTINGS as usize] = [0; NUM_LOAD_SYNC_SETTINGS as usize];
    load_sync_util_thres: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    load_sync_util_thres_60fps: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    load_sync_low_pct: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    load_sync_low_pct_60fps: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    load_sync_high_pct: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    load_sync_high_pct_60fps: [[u32; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize] = [[0; MAX_CLUSTERS as usize]; MAX_CLUSTERS as usize];
    sysctl_force_frequent_yielder: u32 = 0;
    sysctl_pipeline_special_task_util_thres: u32 = 0;
    sysctl_pipeline_non_special_task_util_thres: u32 = 0;
    sysctl_pipeline_pin_thres_low_pct: u32 = 0;
    sysctl_pipeline_pin_thres_high_pct: u32 = 0;
    sysctl_single_thread_pipeline: u32 = 0;
    sysctl_walt_features: u32 = 0;
    sysctl_pipeline_force_config: u32 = 0;
    sysctl_topapp_weight_pct: u32 = 0;
    lib_update_cnt: u8 = 0;
    pipeline_special_task: *mut task_struct = null_mut();
    sysctl_frame_boundary_us: c_ulong = 0;
    sysctl_bitmap: [c_ulong; 1] = [0; 1];
);

storage!(".data",
    cgroup_names: [*mut c_char; ANDROID_CGROUPS as usize] = [
        c"".as_ptr().cast_mut().cast(),
        c"top-app".as_ptr().cast_mut().cast(),
        c"foreground".as_ptr().cast_mut().cast(),
        c"background".as_ptr().cast_mut().cast(),
    ];
    sysctl_sched_sbt_enable: u32 = 1;
    sysctl_pipeline_rearrange_delay_ms: [u32; 2] = [100, 4];
);

storage!(".data..read_mostly",
    sysctl_sched_coloc_downmigrate_ns: u32 = 0;
    sysctl_sched_group_downmigrate_pct: u32 = 0;
    sysctl_sched_group_upmigrate_pct: u32 = 0;
    sysctl_sched_window_stats_policy: u32 = 0;
);

macro_rules! private_storage {
    ($section:literal, $($name:ident: $type:ty = $value:expr;)*) => {
        $(
            #[link_section = $section]
            static mut $name: $type = $value;
        )*
    };
}

macro_rules! data {
    ($place:expr) => {
        addr_of!($place).cast_mut().cast()
    };
}

macro_rules! entry {
    ($name:literal, $data:expr, $bytes:expr, $mode:literal, $handler:path $(,)?) => {
        entry!(
            $name,
            $data,
            $bytes,
            $mode,
            $handler,
            null_mut(),
            null_mut()
        )
    };
    ($name:literal, $data:expr, $bytes:expr, $mode:literal, $handler:path, $min:expr, $max:expr $(,)?) => {
        // SAFETY: Each entry retains the legacy handler, data representation, byte count,
        // bounds and permissions. The handlers and their data have kernel lifetime.
        unsafe {
            Entry::from_raw(ctl_table {
                procname: $name.as_ptr().cast(),
                data: $data,
                maxlen: ($bytes) as i32,
                mode: $mode,
                proc_handler: Some($handler),
                poll: null_mut(),
                extra1: $min,
                extra2: $max,
            })
        }
    };
}

const INT: usize = size_of::<i32>();
const UINT: usize = size_of::<u32>();

#[no_mangle]
#[link_section = ".rodata"]
static sched_user_hint_max: i32 = 1000;

private_storage!(".data",
    NEG_FIVE: i32 = -5;
    THREE: i32 = 3;
    FOUR: i32 = 4;
    FIVE: i32 = 5;
    TWO: i32 = 2;
    TWO_HUNDRED_FIFTY_FIVE: i32 = 255;
    NS_PER_SEC: u32 = 1_000_000_000;
    ONE_HUNDRED_THOUSAND: u32 = 100000;
    TWO_HUNDRED_MILLION: u32 = 200000000;
    ONE_HUNDRED: i32 = 100;
    ONE_THOUSAND: i32 = 1000;
    ONE_THOUSAND_TWENTY_FOUR: i32 = 1024;
    TWO_THOUSAND: i32 = 2000;
    MAX_NR_PIPELINE: i32 = MAX_PIPELINE_TASKS as i32;
    MIN_CFS_BOOST_PRIO: u32 = 99;
    MAX_CFS_BOOST_PRIO: u32 = 119;
    SYSCTL_TASK_READ_PID: i32 = 1;
    SYSCTL_SCHED_SIBLING_CLUSTER_MAP: [i32; 4] = [-1, -1, -1, -1];
);

private_storage!(".bss",
    SYSCTL_FRAME_RATE: u32 = 0;
);

pub(crate) static CLUSTER_0: Table<4> = Table::new([
    entry!(
        c"sched_topapp_updownmigrate",
        data!(sysctl_sched_topapp_updownmigrate_0),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_foreground_updownmigrate",
        data!(sysctl_sched_foreground_updownmigrate_0),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_background_updownmigrate",
        data!(sysctl_sched_background_updownmigrate_0),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_other_cgroup_updownmigrate",
        data!(sysctl_sched_other_cgroup_updownmigrate_0),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
]);

pub(crate) static CLUSTER_1: Table<4> = Table::new([
    entry!(
        c"sched_topapp_updownmigrate",
        data!(sysctl_sched_topapp_updownmigrate_1),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_foreground_updownmigrate",
        data!(sysctl_sched_foreground_updownmigrate_1),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_background_updownmigrate",
        data!(sysctl_sched_background_updownmigrate_1),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_other_cgroup_updownmigrate",
        data!(sysctl_sched_other_cgroup_updownmigrate_1),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
]);

pub(crate) static CLUSTER_2: Table<4> = Table::new([
    entry!(
        c"sched_topapp_updownmigrate",
        data!(sysctl_sched_topapp_updownmigrate_2),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_foreground_updownmigrate",
        data!(sysctl_sched_foreground_updownmigrate_2),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_background_updownmigrate",
        data!(sysctl_sched_background_updownmigrate_2),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
    entry!(
        c"sched_other_cgroup_updownmigrate",
        data!(sysctl_sched_other_cgroup_updownmigrate_2),
        NUM_UPDOWN_SETTINGS as usize * UINT,
        0o644,
        files::sched_cgroup_updown_migrate_handler,
    ),
]);

pub(crate) static CLUSTER_01: Table<2> = Table::new([
    entry!(
        c"load_sync_settings",
        data!(sysctl_cluster01_load_sync),
        NUM_LOAD_SYNC_SETTINGS as usize * UINT,
        0o644,
        files::sched_load_sync_handler,
    ),
    entry!(
        c"load_sync_settings_60fps",
        data!(sysctl_cluster01_load_sync_60fps),
        NUM_LOAD_SYNC_SETTINGS as usize * UINT,
        0o644,
        files::sched_load_sync_handler,
    ),
]);

pub(crate) static CLUSTER_02: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster02_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_03: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster03_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_10: Table<2> = Table::new([
    entry!(
        c"load_sync_settings",
        data!(sysctl_cluster10_load_sync),
        NUM_LOAD_SYNC_SETTINGS as usize * UINT,
        0o644,
        files::sched_load_sync_handler,
    ),
    entry!(
        c"load_sync_settings_60fps",
        data!(sysctl_cluster10_load_sync_60fps),
        NUM_LOAD_SYNC_SETTINGS as usize * UINT,
        0o644,
        files::sched_load_sync_handler,
    ),
]);

pub(crate) static CLUSTER_12: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster12_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_13: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster13_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_20: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster20_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_21: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster21_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_23: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster23_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_30: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster30_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_31: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster31_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static CLUSTER_32: Table<1> = Table::new([entry!(
    c"load_sync_settings",
    data!(sysctl_cluster32_load_sync),
    NUM_LOAD_SYNC_SETTINGS as usize * UINT,
    0o644,
    files::sched_load_sync_handler,
)]);

pub(crate) static SMART_FREQ_CLUSTER0: Table<5> = Table::new([
    entry!(
        c"ipc_freq_levels",
        data!(sysctl_ipc_freq_levels_cluster0),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_handler,
    ),
    entry!(
        c"ipc_levels",
        data!(sysctl_ipc_levels_cluster0),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_levels_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_legacy_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_legacy_dump_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_ipc_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_ipc_dump_handler,
    ),
    entry!(
        c"legacy_freq_levels",
        data!(sysctl_legacy_freq_levels_cluster0),
        LEGACY_SMART_FREQ as usize * 2 * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_legacy_freq_handler,
    ),
]);

pub(crate) static SMART_FREQ_CLUSTER1: Table<5> = Table::new([
    entry!(
        c"ipc_freq_levels",
        data!(sysctl_ipc_freq_levels_cluster1),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_handler,
    ),
    entry!(
        c"ipc_levels",
        data!(sysctl_ipc_levels_cluster1),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_levels_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_legacy_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_legacy_dump_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_ipc_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_ipc_dump_handler,
    ),
    entry!(
        c"legacy_freq_levels",
        data!(sysctl_legacy_freq_levels_cluster1),
        LEGACY_SMART_FREQ as usize * 2 * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_legacy_freq_handler,
    ),
]);

pub(crate) static SMART_FREQ_CLUSTER2: Table<5> = Table::new([
    entry!(
        c"ipc_freq_levels",
        data!(sysctl_ipc_freq_levels_cluster2),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_handler,
    ),
    entry!(
        c"ipc_levels",
        data!(sysctl_ipc_levels_cluster2),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_levels_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_legacy_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_legacy_dump_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_ipc_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_ipc_dump_handler,
    ),
    entry!(
        c"legacy_freq_levels",
        data!(sysctl_legacy_freq_levels_cluster2),
        LEGACY_SMART_FREQ as usize * 2 * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_legacy_freq_handler,
    ),
]);

pub(crate) static SMART_FREQ_CLUSTER3: Table<5> = Table::new([
    entry!(
        c"ipc_freq_levels",
        data!(sysctl_ipc_freq_levels_cluster3),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_handler,
    ),
    entry!(
        c"ipc_levels",
        data!(sysctl_ipc_levels_cluster3),
        SMART_FMAX_IPC_MAX as usize * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_ipc_levels_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_legacy_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_legacy_dump_handler,
    ),
    entry!(
        c"sched_smart_freq_dump_ipc_reason",
        null_mut(),
        1024,
        0o444,
        super::smart_freq::sched_smart_freq_ipc_dump_handler,
    ),
    entry!(
        c"legacy_freq_levels",
        data!(sysctl_legacy_freq_levels_cluster3),
        LEGACY_SMART_FREQ as usize * 2 * UINT,
        0o644,
        super::smart_freq::sched_smart_freq_legacy_freq_handler,
    ),
]);

#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
static MAX_INPUT_BOOST_MS: i32 = 100_000;

#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
pub(crate) static INPUT_BOOST_SYSCTLS: Table<3> = Table::new([
    entry!(
        c"input_boost_ms",
        data!(c::sysctl_input_boost_ms),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(MAX_INPUT_BOOST_MS).cast_mut().cast(),
    ),
    entry!(
        c"input_boost_freq",
        data!(c::sysctl_input_boost_freq),
        UINT * WALT_NR_CPUS as usize,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_boost_on_input",
        data!(c::sysctl_sched_boost_on_input),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
]);

/// Nodes of the 6.1 WALT that the userspace of devices shipped with it still writes.
#[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
pub(crate) static LEGACY_SYSCTLS: Table<1> = Table::new([entry!(
    c"sched_fmax_cap",
    data!(sysctl_freq_cap),
    UINT * MAX_CLUSTERS as usize,
    0o644,
    super::smart_freq::sched_fmax_cap_handler,
)]);

pub(crate) static WALT_TABLE: Table<85> = Table::new([
    entry!(
        c"sched_user_hint",
        data!(c::sysctl_sched_user_hint),
        UINT,
        0o644,
        files::walt_proc_user_hint_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(sched_user_hint_max).cast_mut().cast(),
    ),
    entry!(
        c"sched_window_stats_policy",
        data!(sysctl_sched_window_stats_policy),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(FOUR).cast_mut().cast(),
    ),
    entry!(
        c"sched_group_upmigrate",
        data!(sysctl_sched_group_upmigrate_pct),
        UINT,
        0o644,
        files::walt_proc_group_thresholds_handler,
    ),
    entry!(
        c"sched_group_downmigrate",
        data!(sysctl_sched_group_downmigrate_pct),
        UINT,
        0o644,
        files::walt_proc_group_thresholds_handler,
    ),
    entry!(
        c"sched_boost",
        data!(sysctl_sched_boost),
        UINT,
        0o644,
        super::boost::sched_boost_handler,
        addr_of!(NEG_FIVE).cast_mut().cast(),
        addr_of!(FIVE).cast_mut().cast(),
    ),
    entry!(
        c"sched_conservative_pl",
        data!(sysctl_sched_conservative_pl),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_many_wakeup_threshold",
        data!(sysctl_sched_many_wakeup_threshold),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        addr_of!(TWO).cast_mut().cast(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_walt_rotate_big_tasks",
        data!(sysctl_sched_walt_rotate_big_tasks),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_min_task_util_for_boost",
        data!(sysctl_sched_min_task_util_for_boost),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_min_task_util_for_uclamp",
        data!(sysctl_sched_min_task_util_for_uclamp),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_min_task_util_for_colocation",
        data!(sysctl_sched_min_task_util_for_colocation),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_coloc_downmigrate_ns",
        data!(sysctl_sched_coloc_downmigrate_ns),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
    ),
    entry!(
        c"sched_task_unfilter_period",
        data!(sysctl_sched_task_unfilter_period),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::One.as_raw(),
        addr_of!(TWO_HUNDRED_MILLION).cast_mut().cast(),
    ),
    entry!(
        c"sched_busy_hysteresis_enable_cpus",
        data!(sysctl_sched_busy_hyst_enable_cpus),
        UINT,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(TWO_HUNDRED_FIFTY_FIVE).cast_mut().cast(),
    ),
    entry!(
        c"sched_busy_hyst_ns",
        data!(sysctl_sched_busy_hyst),
        UINT,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(NS_PER_SEC).cast_mut().cast(),
    ),
    entry!(
        c"sched_coloc_busy_hysteresis_enable_cpus",
        data!(sysctl_sched_coloc_busy_hyst_enable_cpus),
        UINT,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(TWO_HUNDRED_FIFTY_FIVE).cast_mut().cast(),
    ),
    entry!(
        c"sched_coloc_busy_hyst_cpu_ns",
        data!(sysctl_sched_coloc_busy_hyst_cpu),
        UINT * WALT_NR_CPUS as usize,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(NS_PER_SEC).cast_mut().cast(),
    ),
    entry!(
        c"sched_coloc_busy_hyst_max_ms",
        data!(sysctl_sched_coloc_busy_hyst_max_ms),
        UINT,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_HUNDRED_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_coloc_busy_hyst_cpu_busy_pct",
        data!(sysctl_sched_coloc_busy_hyst_cpu_busy_pct),
        UINT * WALT_NR_CPUS as usize,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_HUNDRED).cast_mut().cast(),
    ),
    entry!(
        c"sched_util_busy_hysteresis_enable_cpus",
        data!(sysctl_sched_util_busy_hyst_enable_cpus),
        UINT,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(TWO_HUNDRED_FIFTY_FIVE).cast_mut().cast(),
    ),
    entry!(
        c"sched_util_busy_hyst_cpu_ns",
        data!(sysctl_sched_util_busy_hyst_cpu),
        UINT * WALT_NR_CPUS as usize,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(NS_PER_SEC).cast_mut().cast(),
    ),
    entry!(
        c"sched_util_busy_hyst_cpu_util",
        data!(sysctl_sched_util_busy_hyst_cpu_util),
        UINT * WALT_NR_CPUS as usize,
        0o644,
        c::sched_busy_hyst_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_ravg_window_nr_ticks",
        data!(sysctl_sched_ravg_window_nr_ticks),
        UINT,
        0o644,
        files::sched_ravg_window_handler,
    ),
    entry!(
        c"sched_upmigrate",
        data!(sysctl_sched_capacity_margin_up_pct),
        UINT * MAX_MARGIN_LEVELS as usize,
        0o644,
        files::sched_updown_migrate_handler,
    ),
    entry!(
        c"sched_downmigrate",
        data!(sysctl_sched_capacity_margin_dn_pct),
        UINT * MAX_MARGIN_LEVELS as usize,
        0o644,
        files::sched_updown_migrate_handler,
    ),
    entry!(
        c"sched_early_upmigrate",
        data!(sysctl_sched_early_up),
        UINT * MAX_MARGIN_LEVELS as usize,
        0o644,
        files::sched_updown_early_migrate_handler,
    ),
    entry!(
        c"sched_early_downmigrate",
        data!(sysctl_sched_early_down),
        UINT * MAX_MARGIN_LEVELS as usize,
        0o644,
        files::sched_updown_early_migrate_handler,
    ),
    entry!(
        c"walt_rtg_cfs_boost_prio",
        data!(sysctl_walt_rtg_cfs_boost_prio),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        addr_of!(MIN_CFS_BOOST_PRIO).cast_mut().cast(),
        addr_of!(MAX_CFS_BOOST_PRIO).cast_mut().cast(),
    ),
    entry!(
        c"walt_low_latency_task_threshold",
        data!(sysctl_walt_low_latency_task_threshold),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_force_lb_enable",
        data!(super::lb::sysctl_sched_force_lb_enable),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_sync_hint_enable",
        data!(sysctl_sched_sync_hint_enable),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_suppress_region2",
        data!(sysctl_sched_suppress_region2),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_skip_sp_newly_idle_lb",
        data!(sysctl_sched_skip_sp_newly_idle_lb),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_hyst_min_coloc_ns",
        data!(sysctl_sched_hyst_min_coloc_ns),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        null_mut(),
    ),
    entry!(
        c"panic_on_walt_bug",
        data!(sysctl_panic_on_walt_bug),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_lib_name",
        fixup::LIB_NAME.sysctl_ptr().cast(),
        LIB_PATH_LENGTH as usize,
        0o644,
        files::walt_lib_name_handler,
    ),
    entry!(
        c"sched_lib_task",
        fixup::LIB_TASK.sysctl_ptr().cast(),
        LIB_PATH_LENGTH as usize,
        0o644,
        bindings::proc_dostring,
    ),
    entry!(
        c"sched_lib_mask_force",
        fixup::sched_lib_mask_force.as_ptr().cast(),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(TWO_HUNDRED_FIFTY_FIVE).cast_mut().cast(),
    ),
    entry!(
        c"sched_wake_up_idle",
        c::WAKE_UP_IDLE as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_init_task_load",
        c::INIT_TASK_LOAD as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_group_id",
        c::GROUP_ID as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_per_task_boost",
        c::PER_TASK_BOOST as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_per_task_boost_period_ms",
        c::PER_TASK_BOOST_PERIOD_MS as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_low_latency",
        c::LOW_LATENCY as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_pipeline",
        c::PIPELINE as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"task_load_boost",
        c::LOAD_BOOST as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"task_reduce_affinity",
        c::REDUCE_AFFINITY as usize as *mut c_void,
        UINT * 2,
        0o644,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_task_read_pid",
        data!(SYSCTL_TASK_READ_PID),
        INT,
        0o644,
        files::sched_task_read_pid_handler,
        Bound::<i32>::One.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_enable_tp",
        data!(super::tp::sysctl_sched_dynamic_tp_enable),
        UINT,
        0o644,
        super::tp::sched_dynamic_tp_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_asymcap_boost",
        data!(sysctl_sched_asymcap_boost),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_cluster_util_thres_pct",
        data!(sysctl_sched_cluster_util_thres_pct),
        UINT,
        0o644,
        files::sched_cluster_util_thres_pct_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_cluster_util_thres_pct_clust",
        data!(sysctl_sched_cluster_util_thres_pct_clust),
        UINT * MAX_CLUSTERS as usize,
        0o644,
        files::sched_cluster_util_thres_pct_clust_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_idle_enough",
        data!(sysctl_sched_idle_enough),
        UINT,
        0o644,
        files::sched_idle_enough_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_idle_enough_clust",
        data!(sysctl_sched_idle_enough_clust),
        UINT * MAX_CLUSTERS as usize,
        0o644,
        files::sched_idle_enough_clust_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_long_running_rt_task_ms",
        data!(sysctl_sched_long_running_rt_task_ms),
        UINT,
        0o644,
        super::rt::sched_long_running_rt_task_ms_handler,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(TWO_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_ed_boost",
        data!(sysctl_ed_boost_pct),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_HUNDRED).cast_mut().cast(),
    ),
    entry!(
        c"sched_em_inflate_pct",
        data!(sysctl_em_inflate_pct),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        addr_of!(ONE_HUNDRED).cast_mut().cast(),
        addr_of!(ONE_THOUSAND).cast_mut().cast(),
    ),
    entry!(
        c"sched_em_inflate_thres",
        data!(sysctl_em_inflate_thres),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_THOUSAND_TWENTY_FOUR).cast_mut().cast(),
    ),
    entry!(
        c"sched_heavy_nr",
        data!(sysctl_sched_heavy_nr),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(MAX_NR_PIPELINE).cast_mut().cast(),
    ),
    entry!(
        c"sched_sbt_enable",
        data!(sysctl_sched_sbt_enable),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_sbt_pause_cpus",
        data!(sysctl_sched_sbt_pause_cpus),
        UINT,
        0o644,
        files::walt_proc_sbt_pause_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_sbt_delay_windows",
        data!(sysctl_sched_sbt_delay_windows),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_cpus",
        data!(sysctl_sched_pipeline_cpus),
        UINT,
        0o644,
        files::walt_proc_pipeline_cpus_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_max_freq_partial_halt",
        data!(sysctl_max_freq_partial_halt),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_high_perf_cluster_freq_cap",
        data!(high_perf_cluster_freq_cap),
        UINT * MAX_CLUSTERS as usize,
        0o644,
        files::sched_freq_cap_handler,
    ),
    entry!(
        c"mpam_part_id",
        c::MPAM_PART_ID as usize as *mut c_void,
        UINT * 2,
        0o444,
        files::sched_task_handler,
    ),
    entry!(
        c"sched_pipeline_special",
        data!(sysctl_sched_pipeline_special),
        UINT,
        0o644,
        files::sched_pipeline_special_handler,
    ),
    entry!(
        c"sched_pipeline_util_thres",
        data!(sysctl_sched_pipeline_util_thres),
        UINT,
        0o644,
        bindings::proc_douintvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_walt_core_util",
        data!(sysctl_sched_walt_core_util),
        UINT * WALT_NR_CPUS as usize,
        0o444,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_busy_boost_pct",
        data!(sysctl_pipeline_busy_boost_pct),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        addr_of!(ONE_HUNDRED).cast_mut().cast(),
    ),
    entry!(
        c"sched_lrpb_active_ms",
        data!(sysctl_sched_lrpb_active_ms),
        UINT * NUM_PIPELINE_BUSY_THRES as usize,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_rearrange_delay_ms",
        data!(sysctl_pipeline_rearrange_delay_ms),
        INT * 2,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::One.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_special_task_util_thres",
        data!(sysctl_pipeline_special_task_util_thres),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_non_special_task_util_thres",
        data!(sysctl_pipeline_non_special_task_util_thres),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_single_thread_pipeline",
        data!(sysctl_single_thread_pipeline),
        UINT,
        0o644,
        files::walt_single_thread_pipeline_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_pipeline_pin_thres_low_pct",
        data!(sysctl_pipeline_pin_thres_low_pct),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_pin_thres_high_pct",
        data!(sysctl_pipeline_pin_thres_high_pct),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_sibling_cluster",
        data!(SYSCTL_SCHED_SIBLING_CLUSTER_MAP),
        INT * 4,
        0o644,
        files::sched_sibling_cluster_handler,
        addr_of!(bindings::sysctl_vals)
            .cast::<i32>()
            .wrapping_add(11)
            .cast_mut()
            .cast(),
        addr_of!(THREE).cast_mut().cast(),
    ),
    entry!(
        c"sched_force_frequent_yielder",
        data!(sysctl_force_frequent_yielder),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_frame_rate",
        data!(SYSCTL_FRAME_RATE),
        UINT,
        0o644,
        files::walt_frame_rate_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"walt_frame_boundary_us",
        null_mut(),
        64,
        0o644,
        files::walt_frame_boundary_handler,
    ),
    entry!(
        c"sched_walt_features",
        data!(sysctl_walt_features),
        UINT,
        0o644,
        files::walt_features_handler,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_pipeline_force_config",
        data!(sysctl_pipeline_force_config),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
    entry!(
        c"sched_freq_cam_cpu_pressure_enable",
        data!(sysctl_sched_freq_cam_cpu02_pressure_enable),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::One.as_raw(),
    ),
    entry!(
        c"sched_topapp_weight_pct",
        data!(sysctl_topapp_weight_pct),
        UINT,
        0o644,
        bindings::proc_dointvec_minmax,
        Bound::<i32>::Zero.as_raw(),
        Bound::<i32>::IntMax.as_raw(),
    ),
]);

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn register_oem_sysctls() {
    // SAFETY: The OEM tables have kernel lifetime and are registered once at setup.
    unsafe { c::walt_oem_register_sysctls() };
}

pub(crate) fn cluster_count() -> i32 {
    // SAFETY: WALT publishes the topology before the one-shot sysctl initialization.
    unsafe { super::read_scalar(addr_of!(c::num_sched_clusters)) }
}

pub(crate) fn retain<const N: usize>(registration: Result<Registration<N>>) {
    let header = registration
        .as_ref()
        .map_or(null_mut(), Registration::as_raw);
    // kmemleak only looks the address up; NULL, from a failed registration, is never tracked.
    lunar::mm::kmemleak_not_leak(header.cast());
    core::mem::forget(registration);
}

/// Installs WALT's permanent sysctl descriptors after the topology has been published.
#[no_mangle]
extern "C" fn walt_register_sysctl() {
    super::super::sysctl::register();
}

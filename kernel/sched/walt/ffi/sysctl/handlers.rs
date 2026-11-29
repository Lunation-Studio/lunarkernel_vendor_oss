// SPDX-License-Identifier: GPL-2.0-only

//! Raw proc-handler entry points and access to scheduler state used by them.

use super::*;
use crate::ffi::avg::Cluster;
use core::{
    mem::MaybeUninit,
    ptr::addr_of_mut,
    sync::atomic::{
        AtomicU8,
        Ordering::Relaxed, //
    }, //
};
use kernel::{
    error::Error,
    task::Task, //
};
use lunar::{
    module_param::Scalar,
    sync::aref::ARef,
    sysctl::{
        Parser,
        Request, //
    }, //
};

macro_rules! handler {
    ($name:ident, $parser:expr) => {
        #[no_mangle]
        pub(super) unsafe extern "C" fn $name(
            table: *const ctl_table,
            write: i32,
            buffer: *mut c_void,
            len: *mut usize,
            pos: *mut i64,
        ) -> i32 {
            // SAFETY: The proc core provides exclusive staging storage and the registered
            // table retains the data, type and bounds for this handler's numeric parser.
            let mut request = unsafe { Request::from_raw(table, write, buffer, len, pos, $parser) };
            crate::sysctl::$name(&mut request).map_or_else(Error::to_errno, |()| 0)
        }
    };
}

handler!(walt_proc_group_thresholds_handler, Some(Parser::Int));

handler!(walt_lib_name_handler, Some(Parser::String));

handler!(walt_proc_user_hint_handler, Some(Parser::IntMinMax));

handler!(walt_proc_sbt_pause_handler, Some(Parser::IntMinMax));

handler!(walt_proc_pipeline_cpus_handler, Some(Parser::IntMinMax));

handler!(walt_features_handler, None);

handler!(sched_pipeline_special_handler, Some(Parser::IntMinMax));

handler!(walt_single_thread_pipeline_handler, None);

handler!(sched_ravg_window_handler, None);

handler!(sched_task_read_pid_handler, Some(Parser::IntMinMax));

handler!(sched_task_handler, None);

handler!(sched_updown_migrate_handler, Some(Parser::Int));

handler!(sched_cgroup_updown_migrate_handler, Some(Parser::Int));

handler!(sched_updown_early_migrate_handler, Some(Parser::Int));

handler!(sched_freq_cap_handler, Some(Parser::Int));

handler!(sched_idle_enough_handler, Some(Parser::UintMinMax));

handler!(sched_idle_enough_clust_handler, Some(Parser::IntMinMax));

handler!(
    sched_cluster_util_thres_pct_handler,
    Some(Parser::UintMinMax)
);

handler!(
    sched_cluster_util_thres_pct_clust_handler,
    Some(Parser::IntMinMax)
);

handler!(sched_load_sync_handler, Some(Parser::Int));

handler!(sched_sibling_cluster_handler, Some(Parser::IntMinMax));

handler!(walt_frame_rate_handler, Some(Parser::IntMinMax));

handler!(walt_frame_boundary_handler, None);

#[derive(Clone, Copy)]
pub(crate) struct Slot<T: Scalar>(*mut T);

impl<T: Scalar> Slot<T> {
    pub(crate) fn get(self) -> T {
        // SAFETY: Slots are constructed only for aligned, permanently initialized C scalars.
        unsafe { T::read(self.0) }
    }

    pub(crate) fn set(self, value: T) {
        // SAFETY: The slot identifies permanent writable storage and is accessed as a scalar.
        unsafe { T::write(self.0, value) };
    }

    pub(crate) fn is_entry(self, request: &Request<'_>) -> bool {
        self.0.cast() == request.data()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Slots<T: Scalar, const N: usize>(*mut [T; N]);

impl<T: Scalar, const N: usize> Slots<T, N> {
    pub(crate) fn iter(self) -> impl Iterator<Item = Slot<T>> {
        (0..N).map(move |index| Slot(self.0.cast::<T>().wrapping_add(index)))
    }

    pub(crate) fn is_entry(self, request: &Request<'_>) -> bool {
        self.0.cast() == request.data()
    }
}

macro_rules! scalar_slots {
    ($($name:ident: $ty:ty = $value:expr;)*) => {$(
        pub(crate) fn $name() -> Slot<$ty> {
            Slot(addr_of_mut!($value))
        }
    )*};
}

macro_rules! array_slots {
    ($($name:ident: $ty:ty, $len:ident = $value:expr;)*) => {$(
        pub(crate) fn $name() -> Slots<$ty, $len> {
            Slots(addr_of_mut!($value))
        }
    )*};
}

pub(crate) const CLUSTER_COUNT: usize = MAX_CLUSTERS as usize;
pub(crate) const MARGIN_LEVELS: usize = MAX_MARGIN_LEVELS as usize;
pub(crate) const UPDOWN_SETTINGS: usize = NUM_UPDOWN_SETTINGS as usize;
pub(crate) const HZ: u32 = c::WALT_SYSCTL_HZ;
pub(crate) const MARGIN_SCALE: u32 = c::WALT_SYSCTL_SCALE;
pub(crate) const LIB_GENERATIONS: u8 = c::LIB_UPDATE_CNT_MAX as u8;
pub(crate) const LIB_NAME_LEN: usize = LIB_PATH_LENGTH as usize;

scalar_slots! {
    group_up: u32 = sysctl_sched_group_upmigrate_pct;
    group_down: u32 = sysctl_sched_group_downmigrate_pct;
    user_hint: u32 = c::sysctl_sched_user_hint;
    sbt_pause_cpus: u32 = sysctl_sched_sbt_pause_cpus;
    pipeline_cpus: u32 = sysctl_sched_pipeline_cpus;
    pipeline_lower: u32 = c::pipeline_lower_cluster_id;
    pipeline_higher: u32 = c::pipeline_higher_cluster_id;
    single_cluster_pipeline: bool = c::single_cluster_pipeline;
    features: u32 = sysctl_walt_features;
    pipeline_special: u32 = sysctl_sched_pipeline_special;
    single_thread_pipeline: u32 = c::sysctl_single_thread_pipeline;
    window_ticks: u32 = sysctl_sched_ravg_window_nr_ticks;
    task_read_pid: i32 = SYSCTL_TASK_READ_PID;
    cgroup_margin_mode: u32 = use_cgroup_margin;
    idle_enough: u32 = sysctl_sched_idle_enough;
    util_threshold: u32 = sysctl_sched_cluster_util_thres_pct;
    frame_rate: u32 = SYSCTL_FRAME_RATE;
}

array_slots! {
    margin_up_pct: u32, MARGIN_LEVELS = sysctl_sched_capacity_margin_up_pct;
    margin_down_pct: u32, MARGIN_LEVELS = sysctl_sched_capacity_margin_dn_pct;
    early_up: u32, MARGIN_LEVELS = sysctl_sched_early_up;
    early_down: u32, MARGIN_LEVELS = sysctl_sched_early_down;
    freq_cap: u32, CLUSTER_COUNT = high_perf_cluster_freq_cap;
    idle_enough_clusters: u32, CLUSTER_COUNT = sysctl_sched_idle_enough_clust;
    util_threshold_clusters: u32, CLUSTER_COUNT = sysctl_sched_cluster_util_thres_pct_clust;
    sibling_map: i32, CLUSTER_COUNT = SYSCTL_SCHED_SIBLING_CLUSTER_MAP;
}

#[derive(Clone, Copy)]
pub(crate) enum Cgroup {
    Other = c::sched_cgroup_type_ANDROID_CGROUP_OTHER as isize,
    TopApp = c::sched_cgroup_type_ANDROID_CGROUP_TOPAPP as isize,
    Foreground = c::sched_cgroup_type_ANDROID_CGROUP_FOREGROUND as isize,
    Background = c::sched_cgroup_type_ANDROID_CGROUP_BACKGROUND as isize,
}

pub(crate) fn cgroup_entry(
    request: &Request<'_>,
) -> Option<(Slots<u32, UPDOWN_SETTINGS>, Cgroup, usize)> {
    let entries = [
        (
            Cgroup::TopApp,
            [
                Slots(addr_of_mut!(sysctl_sched_topapp_updownmigrate_0)),
                Slots(addr_of_mut!(sysctl_sched_topapp_updownmigrate_1)),
                Slots(addr_of_mut!(sysctl_sched_topapp_updownmigrate_2)),
            ],
        ),
        (
            Cgroup::Foreground,
            [
                Slots(addr_of_mut!(sysctl_sched_foreground_updownmigrate_0)),
                Slots(addr_of_mut!(sysctl_sched_foreground_updownmigrate_1)),
                Slots(addr_of_mut!(sysctl_sched_foreground_updownmigrate_2)),
            ],
        ),
        (
            Cgroup::Background,
            [
                Slots(addr_of_mut!(sysctl_sched_background_updownmigrate_0)),
                Slots(addr_of_mut!(sysctl_sched_background_updownmigrate_1)),
                Slots(addr_of_mut!(sysctl_sched_background_updownmigrate_2)),
            ],
        ),
        (
            Cgroup::Other,
            [
                Slots(addr_of_mut!(sysctl_sched_other_cgroup_updownmigrate_0)),
                Slots(addr_of_mut!(sysctl_sched_other_cgroup_updownmigrate_1)),
                Slots(addr_of_mut!(sysctl_sched_other_cgroup_updownmigrate_2)),
            ],
        ),
    ];
    entries.into_iter().find_map(|(cgroup, arrays)| {
        arrays.into_iter().enumerate().find_map(|(cluster, slots)| {
            slots.is_entry(request).then_some((slots, cgroup, cluster))
        })
    })
}

fn matrix_slot<const N: usize>(
    matrix: *mut [[u32; CLUSTER_COUNT]; N],
    row: usize,
    col: usize,
) -> Option<Slot<u32>> {
    (row < N && col < CLUSTER_COUNT)
        .then(|| Slot(matrix.cast::<u32>().wrapping_add(row * CLUSTER_COUNT + col)))
}

pub(crate) fn set_margin(up: bool, cgroup: Cgroup, cluster: usize, value: u32) {
    let matrix = if up {
        addr_of_mut!(c::sched_capacity_margin_up)
    } else {
        addr_of_mut!(c::sched_capacity_margin_down)
    };
    if let Some(slot) = matrix_slot(matrix, cgroup as usize, cluster) {
        slot.set(value);
    }
}

pub(crate) fn trace_margin(cluster: usize, cgroup: Cgroup) {
    if cluster < CLUSTER_COUNT {
        // SAFETY: The event indexes the live margin arrays with the checked IDs.
        unsafe {
            c::rust_do_trace_sched_update_updown_migrate_values(cluster as u32, cgroup as u32)
        };
    }
}

pub(crate) fn load_sync_entry(request: &Request<'_>) -> Option<([Slot<u32>; 3], Slots<u32, 3>)> {
    let entries = [
        (0, 1, false, Slots(addr_of_mut!(sysctl_cluster01_load_sync))),
        (
            0,
            1,
            true,
            Slots(addr_of_mut!(sysctl_cluster01_load_sync_60fps)),
        ),
        (0, 2, false, Slots(addr_of_mut!(sysctl_cluster02_load_sync))),
        (0, 3, false, Slots(addr_of_mut!(sysctl_cluster03_load_sync))),
        (1, 0, false, Slots(addr_of_mut!(sysctl_cluster10_load_sync))),
        (
            1,
            0,
            true,
            Slots(addr_of_mut!(sysctl_cluster10_load_sync_60fps)),
        ),
        (1, 2, false, Slots(addr_of_mut!(sysctl_cluster12_load_sync))),
        (1, 3, false, Slots(addr_of_mut!(sysctl_cluster13_load_sync))),
        (2, 0, false, Slots(addr_of_mut!(sysctl_cluster20_load_sync))),
        (2, 1, false, Slots(addr_of_mut!(sysctl_cluster21_load_sync))),
        (2, 3, false, Slots(addr_of_mut!(sysctl_cluster23_load_sync))),
        (3, 0, false, Slots(addr_of_mut!(sysctl_cluster30_load_sync))),
        (3, 1, false, Slots(addr_of_mut!(sysctl_cluster31_load_sync))),
        (3, 2, false, Slots(addr_of_mut!(sysctl_cluster32_load_sync))),
    ];
    let (from, to, fps60, values) = entries
        .into_iter()
        .find(|(_, _, _, slots)| slots.is_entry(request))?;
    let [util, low, high] = if fps60 {
        [
            addr_of_mut!(load_sync_util_thres_60fps),
            addr_of_mut!(load_sync_low_pct_60fps),
            addr_of_mut!(load_sync_high_pct_60fps),
        ]
    } else {
        [
            addr_of_mut!(load_sync_util_thres),
            addr_of_mut!(load_sync_low_pct),
            addr_of_mut!(load_sync_high_pct),
        ]
    };
    Some((
        [
            matrix_slot(util, from, to)?,
            matrix_slot(low, from, to)?,
            matrix_slot(high, from, to)?,
        ],
        values,
    ))
}

pub(crate) fn update_group_thresholds() {
    // SAFETY: The first possible CPU's rq is permanent. This pairs the same raw rq
    // lock and saved IRQ flags, nested inside the group-threshold sysctl mutex.
    unsafe {
        let flags = c::walt_sysctl_lock_threshold_rq();
        c::walt_update_group_thresholds();
        c::walt_sysctl_unlock_threshold_rq(flags);
    }
}

pub(crate) fn set_lib_generation(value: u8) {
    // SAFETY: The counter is a resident byte and fixup samples it with relaxed atomic loads.
    unsafe { AtomicU8::from_ptr(addr_of_mut!(lib_update_cnt)) }.store(value, Relaxed);
}

pub(crate) fn queue_user_hint_reset() {
    // SAFETY: The jiffies sample, reset deadline and initialized IRQ work have kernel lifetime.
    unsafe {
        let now = addr_of!(c::jiffies).read_volatile();
        addr_of_mut!(c::sched_user_hint_reset_time).write_volatile(now.wrapping_add(HZ as c_ulong));
        c::walt_sysctl_queue_migration(addr_of_mut!(c::walt_migration_irq_work));
    }
}

pub(crate) fn configure_single_thread(value: u32) {
    // SAFETY: WALT has published the pipeline state before registering this sysctl.
    unsafe { c::walt_configure_single_thread_pipeline(value) };
}

pub(crate) fn update_window_ticks() {
    // SAFETY: The callback runs in process context after publishing an allowed window size.
    unsafe { c::sched_window_nr_ticks_change() };
}

pub(crate) fn set_bitmap(value: u32) {
    // SAFETY: bitmap_copy for WALT_NR_CPUS copies a single full unsigned long.
    unsafe {
        addr_of_mut!(sysctl_bitmap)
            .cast::<c_ulong>()
            .write_volatile(value as c_ulong)
    };
}

pub(crate) fn copy_sbt_bitmap() {
    // SAFETY: Both masks have permanent storage. The SBT sysctl serializes its updates.
    unsafe {
        c::walt_sysctl_copy_mask(
            addr_of_mut!(c::cpus_for_sbt_pause),
            addr_of!(sysctl_bitmap).cast(),
        )
    };
}

pub(crate) fn copy_pipeline_bitmap() {
    // SAFETY: Both masks have permanent storage. The pipeline sysctl serializes its updates.
    unsafe {
        c::walt_sysctl_copy_mask(
            addr_of_mut!(c::cpus_for_pipeline),
            addr_of!(sysctl_bitmap).cast(),
        )
    };
}

pub(crate) fn cluster_intersects_bitmap(cluster: &Cluster) -> bool {
    // SAFETY: The cluster has a published topology mask and the bitmap is permanent.
    unsafe {
        c::walt_sysctl_mask_intersects(
            addr_of!((*cluster.as_ptr()).cpus),
            addr_of!(sysctl_bitmap).cast(),
        )
    }
}

pub(crate) fn set_sibling(cluster: &Cluster, sibling: i32) {
    // SAFETY: The cluster remains live after registration and the sibling ID is a single byte.
    unsafe { addr_of_mut!((*cluster.as_ptr()).sibling_cluster).write_volatile(sibling as i8) };
}

pub(crate) fn clear_special_task() {
    // SAFETY: The C helper locks the initialized heavy-task state before clearing the pointer.
    unsafe { c::remove_special_task() };
}

pub(crate) fn set_special_task(task: ARef<Task>) {
    let ptr = task.as_ptr();
    drop(task);
    // SAFETY: The C helper only publishes the address under heavy_lock. As in the original
    // handler, the lookup reference is released before publishing this unowned identity.
    unsafe { c::set_special_task(ptr) };
}

pub(crate) fn frame_boundary() -> usize {
    Slot(addr_of_mut!(sysctl_frame_boundary_us).cast::<usize>()).get()
}

pub(crate) fn set_frame_boundary(value: usize) {
    Slot(addr_of_mut!(sysctl_frame_boundary_us).cast::<usize>()).set(value);
}

pub(crate) const BOOST_NONE: i32 = c::WALT_SYSCTL_BOOST_NONE as i32;
pub(crate) const BOOST_END: i32 = c::WALT_SYSCTL_BOOST_END as i32;
pub(crate) const LOW_LATENCY_BIT: u8 = c::WALT_SYSCTL_PROCFS as u8;
pub(crate) const PIPELINE_BIT: u8 = c::WALT_SYSCTL_PIPELINE as u8;

macro_rules! task_fields {
    ($($name:ident = $value:path),+ $(,)?) => {
        pub(crate) enum TaskField { $($name),+ }

        impl TaskField {
            pub(crate) fn from_param(param: u32) -> Option<Self> {
                match param {
                    $($value => Some(Self::$name),)+
                    _ => None,
                }
            }
        }
    };
}

task_fields! {
    WakeUpIdle = c::WAKE_UP_IDLE,
    InitLoad = c::INIT_TASK_LOAD,
    GroupId = c::GROUP_ID,
    Boost = c::PER_TASK_BOOST,
    BoostPeriod = c::PER_TASK_BOOST_PERIOD_MS,
    LowLatency = c::LOW_LATENCY,
    Pipeline = c::PIPELINE,
    LoadBoost = c::LOAD_BOOST,
    ReduceAffinity = c::REDUCE_AFFINITY,
    MpamPartId = c::MPAM_PART_ID,
}

pub(crate) struct SysctlTask {
    task: ARef<Task>,
    wts: core::ptr::NonNull<c::walt_task_struct>,
}

macro_rules! task_accessors {
    ($($get:ident, $set:ident, $field:ident: $ty:ty;)*) => {$(
        pub(crate) fn $get(&self) -> $ty {
            // SAFETY: The task reference pins initialized WALT vendor data. Only a scalar is read.
            unsafe { addr_of!((*self.wts.as_ptr()).$field).read_volatile() }
        }

        pub(crate) fn $set(&self, value: $ty) {
            // SAFETY: The task reference pins vendor data. The PID mutex serializes sysctl writers.
            unsafe { addr_of_mut!((*self.wts.as_ptr()).$field).write_volatile(value) };
        }
    )*};
}

impl SysctlTask {
    pub(crate) fn lookup(pid: i32) -> Option<Self> {
        let task = lunar::task::get_by_vpid(pid)?;
        // SAFETY: The referenced task keeps its WALT vendor allocation alive.
        let wts = core::ptr::NonNull::new(unsafe { c::walt_vendor_task(task.as_ptr()) }.cast())?;
        Some(Self { task, wts })
    }

    task_accessors! {
        wake_up_idle, set_wake_up_idle, wake_up_idle: bool;
        init_load, set_init_load, init_load_pct: u32;
        boost, set_boost, boost: i32;
        boost_period, set_boost_period, boost_period: u64;
        low_latency, set_low_latency, low_latency: u8;
        load_boost, set_load_boost, load_boost: i32;
    }

    pub(crate) fn group_id(&self) -> u32 {
        // SAFETY: The task remains referenced for the duration of the C lookup.
        unsafe { c::sched_get_group_id(self.task.as_ptr()) }
    }

    pub(crate) fn set_group_id(&self, value: u32) -> Result {
        // SAFETY: The task remains referenced and C manages the group and task locks.
        kernel::error::to_result(unsafe { c::sched_set_group_id(self.task.as_ptr(), value) })
    }

    pub(crate) fn update_boost_expiry(&self) {
        // SAFETY: The task pins the storage, and the PID mutex serializes sysctl writers.
        unsafe {
            let expiry = c::sched_clock().wrapping_add(self.boost_period());
            addr_of_mut!((*self.wts.as_ptr()).boost_expires).write_volatile(expiry);
        };
    }

    pub(crate) fn set_boosted_load(&self, value: i64) {
        // SAFETY: The task reference pins the WALT storage for this scalar write.
        unsafe { addr_of_mut!((*self.wts.as_ptr()).boosted_task_load).write_volatile(value) };
    }

    pub(crate) fn mpam_part_id(&self) -> u8 {
        // SAFETY: The reference pins the task and its vendor data for this scalar read.
        unsafe { addr_of!((*self.wts.as_ptr()).mpam_part_id).read_volatile() }
    }

    pub(crate) fn reduce_mask(&self) -> u32 {
        // SAFETY: The referenced task's WALT cpumask contains at least one bitmap word.
        unsafe {
            addr_of!((*self.wts.as_ptr()).reduce_mask.bits)
                .cast::<c_ulong>()
                .read_volatile() as u32
        }
    }

    pub(crate) fn copy_reduce_bitmap(&self) {
        // SAFETY: The task pins its WALT mask. The source bitmap has permanent storage.
        unsafe {
            c::walt_sysctl_copy_mask(
                addr_of_mut!((*self.wts.as_ptr()).reduce_mask),
                addr_of!(sysctl_bitmap).cast(),
            )
        };
    }

    pub(crate) fn with_rq(&self, apply: impl FnOnce(&TaskRq<'_>) -> Result) -> Result {
        let mut flags = MaybeUninit::uninit();
        // SAFETY: The task is referenced. The PID mutex is held before the rq and PI locks.
        let rq = unsafe { c::walt_sysctl_task_rq_lock(self.task.as_ptr(), flags.as_mut_ptr()) };
        let guard = TaskRq {
            task: self,
            rq,
            flags: &mut flags,
        };
        apply(&guard)
    }

    #[inline(always)]
    pub(crate) fn trace_update(&self, param: i32, value: i32) {
        // SAFETY: The task remains referenced. The wrapper skips its own frame when
        // recording the caller addresses of the inlined Rust handler body.
        unsafe { c::walt_sysctl_trace_task(self.task.as_ptr(), param, value) };
    }
}

pub(crate) struct TaskRq<'a> {
    task: &'a SysctlTask,
    rq: *mut lunar::ffi::c_void,
    flags: &'a mut MaybeUninit<c::rq_flags>,
}

impl TaskRq<'_> {
    pub(crate) fn is_dead(&self) -> bool {
        // SAFETY: The guard holds both the rq and task PI locks and pins the task.
        unsafe { c::walt_sysctl_task_dead(self.task.task.as_ptr()) }
    }

    pub(crate) fn add_pipeline(&self) -> Result {
        // SAFETY: The task's rq and PI locks cover pipeline enrollment.
        kernel::error::to_result(unsafe { c::add_pipeline(self.task.wts.as_ptr()) })
    }

    pub(crate) fn remove_pipeline(&self) {
        // SAFETY: The task's rq and PI locks cover pipeline removal.
        unsafe { c::remove_pipeline(self.task.wts.as_ptr()) };
    }
}

impl Drop for TaskRq<'_> {
    fn drop(&mut self) {
        // SAFETY: This guard releases the same rq/PI locks and restores its saved IRQ flags.
        unsafe {
            c::walt_sysctl_task_rq_unlock(self.rq, self.task.task.as_ptr(), self.flags.as_mut_ptr())
        };
    }
}

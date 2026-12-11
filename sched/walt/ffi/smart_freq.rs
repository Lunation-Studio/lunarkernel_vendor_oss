// SPDX-License-Identifier: GPL-2.0-only

//! Smart freq's C-visible state, the cluster and per-CPU scheduler data that it reads, its
//! trace events, the proc handlers of its sysctls and the C entry points.

use core::{
    ffi::CStr,
    ptr::{
        addr_of,
        addr_of_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicPtr,
        AtomicU32,
        AtomicU64,
        AtomicUsize,
        Ordering::Relaxed, //
    }, //
};
use lunar::{
    bindings::ctl_table,
    cpu::{
        CpuMaskRef,
        PossibleCpu, //
    },
    error::Error,
    ffi::{
        c_char,
        c_ulong,
        c_void, //
    },
    sync::read_once,
    sysctl::{
        Parser,
        Request, //
    }, //
};

use super::generated as c;

pub(crate) const CLUSTERS: usize = c::MAX_CLUSTERS as usize;
pub(crate) const LEGACY_REASONS: usize = c::smart_freq_legacy_reason_LEGACY_SMART_FREQ as usize;
pub(crate) const IPC_LEVELS: usize = c::smart_freq_ipc_reason_SMART_FMAX_IPC_MAX as usize;
pub(crate) const FREQ_CAPS: usize = c::freq_caps_MAX_FREQ_CAP as usize;
pub(crate) const SMART_FREQ_CAP: usize = c::freq_caps_SMART_FREQ as usize;

pub(crate) const NO_REASON: usize = c::smart_freq_legacy_reason_NO_REASON_SMART_FREQ as usize;
pub(crate) const BOOST: usize = c::smart_freq_legacy_reason_BOOST_SMART_FREQ as usize;

pub(crate) const SUSTAINED_HIGH_UTIL: usize =
    c::smart_freq_legacy_reason_SUSTAINED_HIGH_UTIL_SMART_FREQ as usize;

pub(crate) const BIG_TASKCNT: usize = c::smart_freq_legacy_reason_BIG_TASKCNT_SMART_FREQ as usize;
pub(crate) const TRAILBLAZER: usize = c::smart_freq_legacy_reason_TRAILBLAZER_SMART_FREQ as usize;
pub(crate) const SBT: usize = c::smart_freq_legacy_reason_SBT_SMART_FREQ as usize;

pub(crate) const PIPELINE_60FPS: usize =
    c::smart_freq_legacy_reason_PIPELINE_60FPS_OR_LESSER_SMART_FREQ as usize;

pub(crate) const PIPELINE_90FPS: usize =
    c::smart_freq_legacy_reason_PIPELINE_90FPS_SMART_FREQ as usize;

pub(crate) const PIPELINE_120FPS: usize =
    c::smart_freq_legacy_reason_PIPELINE_120FPS_OR_GREATER_SMART_FREQ as usize;

pub(crate) const THERMAL_ROTATION: usize =
    c::smart_freq_legacy_reason_THERMAL_ROTATION_SMART_FREQ as usize;

pub(crate) const LRPB: usize = c::smart_freq_legacy_reason_LRPB_SMART_FREQ as usize;
pub(crate) const IPC_A: usize = c::smart_freq_ipc_reason_IPC_A as usize;
pub(crate) const IPC_B: usize = c::smart_freq_ipc_reason_IPC_B as usize;

/// C `IPC_PARTICIPATION`.
pub(crate) const IPC_PARTICIPATION: u32 = c::walt_smart_freq_abi_WALT_SF_IPC_PARTICIPATION as u32;

/// C `FREQ_QOS_MAX_DEFAULT_VALUE`.
pub(crate) const FREQ_MAX: u32 = c::walt_smart_freq_abi_WALT_SF_FREQ_MAX as u32;

pub(crate) const RAVG_8MS: u32 = c::SCHED_RAVG_8MS_WINDOW;
pub(crate) const RAVG_12MS: u32 = c::SCHED_RAVG_12MS_WINDOW;
pub(crate) const RAVG_16MS: u32 = c::SCHED_RAVG_16MS_WINDOW;

const SYNC_FREQ_CAP: u32 = c::walt_smart_freq_abi_WALT_SF_SYNC_FREQ_CAP as u32;

const EMPTY_LEGACY: c::smart_freq_legacy_reason_config = c::smart_freq_legacy_reason_config {
    freq_allowed: 0,
    hyst_ns: 0,
};

const EMPTY_IPC: c::smart_freq_ipc_reason_config = c::smart_freq_ipc_reason_config {
    ipc: 0,
    freq_allowed: 0,
    hyst_ns: 0,
};

const EMPTY_STATUS: c::smart_freq_legacy_reason_status =
    c::smart_freq_legacy_reason_status { deactivate_ns: 0 };

/// C `struct smart_freq_cluster_info`, zeroed as C's `.bss`.
const EMPTY_INFO: c::smart_freq_cluster_info = c::smart_freq_cluster_info {
    smart_freq_participation_mask: 0,
    cluster_active_reason: 0,
    cluster_ipc_level: 0,
    min_cycles: 0,
    smart_freq_ipc_participation_mask: 0,
    legacy_reason_config: [EMPTY_LEGACY; LEGACY_REASONS],
    legacy_reason_status: [EMPTY_STATUS; LEGACY_REASONS],
    ipc_reason_config: [EMPTY_IPC; IPC_LEVELS],
};

macro_rules! handler {
    ($name:ident, $parser:expr) => {
        /// The proc handler of the smart freq sysctls of this name.
        ///
        /// # Safety
        /// The proc core calls it with the arguments of a `proc_handler` for one of the table
        /// entries in `ffi/sysctl.rs` that name it.
        #[no_mangle]
        pub(super) unsafe extern "C" fn $name(
            table: *const ctl_table,
            write: i32,
            buffer: *mut c_void,
            len: *mut usize,
            pos: *mut i64,
        ) -> i32 {
            // SAFETY: The proc core provides exclusive staging storage and the registered
            // table retains the data and type for this handler's parser.
            let mut request = unsafe { Request::from_raw(table, write, buffer, len, pos, $parser) };
            crate::smart_freq::$name(&mut request).unwrap_or_else(Error::to_errno)
        }
    };
}

/// The smart freq state of a cluster (C `struct smart_freq_cluster_info *`), one element of
/// `default_freq_config`.
///
/// Readers in the scheduler paths do not lock: every field is sampled or stored as one scalar,
/// as in C. An index past an array reads 0 and drops a store, where C accessed memory past it.
#[derive(Clone, Copy)]
pub(crate) struct Info(NonNull<c::smart_freq_cluster_info>);

impl Info {
    /// `&default_freq_config[index]`; `None` past the array (C reads past it).
    pub(crate) fn config(index: usize) -> Option<Self> {
        if index >= CLUSTERS {
            return None;
        }
        // The index is within the permanent array; no reference is made.
        let ptr = addr_of_mut!(default_freq_config)
            .cast::<c::smart_freq_cluster_info>()
            .wrapping_add(index);
        NonNull::new(ptr).map(Self)
    }

    fn ptr(self) -> *mut c::smart_freq_cluster_info {
        self.0.as_ptr()
    }

    pub(crate) fn mask(self) -> u32 {
        // SAFETY: An `Info` points into the permanent default_freq_config; one aligned u32.
        unsafe {
            let field = addr_of!((*self.ptr()).smart_freq_participation_mask);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn set_mask(self, value: u32) {
        // SAFETY: As in `mask`; C stores the scalar with a plain store.
        unsafe {
            AtomicU32::from_ptr(addr_of_mut!((*self.ptr()).smart_freq_participation_mask).cast())
        }
        .store(value, Relaxed);
    }

    pub(crate) fn ipc_mask(self) -> u32 {
        // SAFETY: As in `mask`.
        unsafe {
            let field = addr_of!((*self.ptr()).smart_freq_ipc_participation_mask);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn set_ipc_mask(self, value: u32) {
        // SAFETY: As in `set_mask`.
        unsafe {
            AtomicU32::from_ptr(
                addr_of_mut!((*self.ptr()).smart_freq_ipc_participation_mask).cast(),
            )
        }
        .store(value, Relaxed);
    }

    pub(crate) fn active(self) -> u32 {
        // SAFETY: As in `mask`.
        unsafe {
            let field = addr_of!((*self.ptr()).cluster_active_reason);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn set_active(self, value: u32) {
        // SAFETY: As in `set_mask`.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.ptr()).cluster_active_reason).cast()) }
            .store(value, Relaxed);
    }

    pub(crate) fn ipc_level(self) -> u32 {
        // SAFETY: As in `mask`.
        unsafe {
            let field = addr_of!((*self.ptr()).cluster_ipc_level);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn set_ipc_level(self, value: u32) {
        // SAFETY: As in `set_mask`.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.ptr()).cluster_ipc_level).cast()) }
            .store(value, Relaxed);
    }

    pub(crate) fn set_min_cycles(self, value: c_ulong) {
        // SAFETY: As in `set_mask`.
        unsafe { AtomicUsize::from_ptr(addr_of_mut!((*self.ptr()).min_cycles).cast()) }
            .store(value, Relaxed);
    }

    fn legacy_config(self, reason: usize) -> Option<*mut c::smart_freq_legacy_reason_config> {
        (reason < LEGACY_REASONS).then(|| {
            // SAFETY: The checked index selects an element of the permanent array.
            unsafe {
                addr_of_mut!((*self.ptr()).legacy_reason_config)
                    .cast::<c::smart_freq_legacy_reason_config>()
                    .add(reason)
            }
        })
    }

    fn ipc_config(self, level: usize) -> Option<*mut c::smart_freq_ipc_reason_config> {
        (level < IPC_LEVELS).then(|| {
            // SAFETY: The checked index selects an element of the permanent array.
            unsafe {
                addr_of_mut!((*self.ptr()).ipc_reason_config)
                    .cast::<c::smart_freq_ipc_reason_config>()
                    .add(level)
            }
        })
    }

    pub(crate) fn legacy_freq(self, reason: usize) -> c_ulong {
        self.legacy_config(reason).map_or(0, |config| {
            // SAFETY: One aligned unsigned long of the permanent array.
            unsafe {
                let field = addr_of!((*config).freq_allowed);
                read_once::read_word::<0>(field.cast()) as c_ulong
            }
        })
    }

    pub(crate) fn set_legacy_freq(self, reason: usize, value: c_ulong) {
        if let Some(config) = self.legacy_config(reason) {
            // SAFETY: As in `legacy_freq`; C stores with a plain store.
            unsafe { AtomicUsize::from_ptr(addr_of_mut!((*config).freq_allowed).cast()) }
                .store(value, Relaxed);
        }
    }

    pub(crate) fn legacy_hyst(self, reason: usize) -> u64 {
        self.legacy_config(reason).map_or(0, |config| {
            // SAFETY: One aligned u64 of the permanent array.
            unsafe {
                let field = addr_of!((*config).hyst_ns);
                read_once::read_u64::<0>(field.cast())
            }
        })
    }

    pub(crate) fn set_legacy_hyst(self, reason: usize, value: u64) {
        if let Some(config) = self.legacy_config(reason) {
            // SAFETY: As in `legacy_hyst`.
            unsafe { AtomicU64::from_ptr(addr_of_mut!((*config).hyst_ns).cast()) }
                .store(value, Relaxed);
        }
    }

    pub(crate) fn deactivate(self, reason: usize) -> u64 {
        if reason >= LEGACY_REASONS {
            return 0;
        }
        // SAFETY: The checked index selects one aligned u64 of the permanent array.
        unsafe {
            let status = addr_of!((*self.ptr()).legacy_reason_status)
                .cast::<c::smart_freq_legacy_reason_status>()
                .add(reason);
            read_once::read_u64::<0>(addr_of!((*status).deactivate_ns).cast())
        }
    }

    pub(crate) fn set_deactivate(self, reason: usize, value: u64) {
        if reason >= LEGACY_REASONS {
            return;
        }
        // SAFETY: As in `deactivate`.
        unsafe {
            let status = addr_of_mut!((*self.ptr()).legacy_reason_status)
                .cast::<c::smart_freq_legacy_reason_status>()
                .add(reason);
            AtomicU64::from_ptr(addr_of_mut!((*status).deactivate_ns).cast()).store(value, Relaxed)
        };
    }

    pub(crate) fn ipc(self, level: usize) -> c_ulong {
        self.ipc_config(level).map_or(0, |config| {
            // SAFETY: One aligned unsigned long of the permanent array.
            unsafe {
                let field = addr_of!((*config).ipc);
                read_once::read_word::<0>(field.cast()) as c_ulong
            }
        })
    }

    pub(crate) fn set_ipc(self, level: usize, value: c_ulong) {
        if let Some(config) = self.ipc_config(level) {
            // SAFETY: As in `ipc`.
            unsafe { AtomicUsize::from_ptr(addr_of_mut!((*config).ipc).cast()) }
                .store(value, Relaxed);
        }
    }

    pub(crate) fn ipc_freq(self, level: usize) -> c_ulong {
        self.ipc_config(level).map_or(0, |config| {
            // SAFETY: One aligned unsigned long of the permanent array.
            unsafe {
                let field = addr_of!((*config).freq_allowed);
                read_once::read_word::<0>(field.cast()) as c_ulong
            }
        })
    }

    pub(crate) fn set_ipc_freq(self, level: usize, value: c_ulong) {
        if let Some(config) = self.ipc_config(level) {
            // SAFETY: As in `ipc_freq`.
            unsafe { AtomicUsize::from_ptr(addr_of_mut!((*config).freq_allowed).cast()) }
                .store(value, Relaxed);
        }
    }

    pub(crate) fn ipc_hyst(self, level: usize) -> u64 {
        self.ipc_config(level).map_or(0, |config| {
            // SAFETY: One aligned u64 of the permanent array.
            unsafe {
                let field = addr_of!((*config).hyst_ns);
                read_once::read_u64::<0>(field.cast())
            }
        })
    }

    /// C `memset()` of the legacy status, legacy config and IPC config arrays to 0.
    pub(crate) fn clear(self) {
        // SAFETY: The three arrays are permanent; smart freq initialization writes them before
        // it publishes `smart_freq_init_done`, as C did.
        unsafe {
            addr_of_mut!((*self.ptr()).legacy_reason_status).write_bytes(0, 1);
            addr_of_mut!((*self.ptr()).legacy_reason_config).write_bytes(0, 1);
            addr_of_mut!((*self.ptr()).ipc_reason_config).write_bytes(0, 1);
        }
    }
}

/// A WALT cluster (C `struct walt_sched_cluster *`). Clusters are permanent once WALT has
/// published its topology.
#[derive(Clone, Copy)]
pub(crate) struct Cluster(NonNull<c::walt_sched_cluster>);

impl Cluster {
    /// # Safety
    /// `ptr` is NULL or a cluster of WALT's published topology.
    pub(crate) unsafe fn from_raw(ptr: *mut c::walt_sched_cluster) -> Option<Self> {
        NonNull::new(ptr).map(Self)
    }

    /// # Safety
    /// `ptr` is a cluster of WALT's published topology.
    pub(crate) unsafe fn from_nonnull(ptr: NonNull<c::walt_sched_cluster>) -> Self {
        Self(ptr)
    }

    fn ptr(self) -> *mut c::walt_sched_cluster {
        self.0.as_ptr()
    }

    /// The clusters in list order (C `for_each_sched_cluster()`).
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        let head = addr_of_mut!(c::cluster_head);
        let mut link = head;
        core::iter::from_fn(move || {
            // SAFETY: The published cluster list is permanent; its links are sampled before
            // each cluster is visited, as list_for_each_entry_rcu() does.
            unsafe {
                link = AtomicPtr::from_ptr(addr_of_mut!((*link).next)).load(Relaxed);
                if link == head {
                    return None;
                }
                let cluster = link
                    .cast::<u8>()
                    .sub(core::mem::offset_of!(c::walt_sched_cluster, list))
                    .cast::<c::walt_sched_cluster>();
                Self::from_raw(cluster)
            }
        })
    }

    /// C `cpu_cluster(cpu)`.
    pub(crate) fn of(cpu: PossibleCpu) -> Option<Self> {
        // SAFETY: A possible CPU indexes its walt_rq, whose cluster pointer WALT publishes
        // with the topology.
        unsafe { Self::from_raw(c::walt_sf_cpu_cluster(cpu.id() as i32)) }
    }

    /// C `sched_cluster[id - 1]`; `None` for cluster 0.
    pub(crate) fn previous(self) -> Option<Self> {
        let id = self.id();
        if id <= 0 || id as usize > c::WALT_NR_CPUS as usize {
            return None;
        }
        // SAFETY: The index is within sched_cluster, whose entries WALT publishes with the
        // topology.
        unsafe {
            let slot = addr_of!(c::sched_cluster)
                .cast::<*mut c::walt_sched_cluster>()
                .add(id as usize - 1);
            Self::from_raw(slot.read())
        }
    }

    pub(crate) fn id(self) -> i32 {
        // SAFETY: The id of a published cluster does not change.
        unsafe { addr_of!((*self.ptr()).id).read() }
    }

    /// The CPUs of the cluster (C `for_each_cpu(cpu, &cluster->cpus)`).
    pub(crate) fn cpus(self) -> impl Iterator<Item = PossibleCpu> {
        // SAFETY: A published cluster's mask is stable.
        let mask = unsafe { CpuMaskRef::from_raw(addr_of!((*self.ptr()).cpus)) };
        mask.iter().map(|cpu| {
            // SAFETY: WALT's cluster masks hold possible CPUs only.
            unsafe { PossibleCpu::new_unchecked(cpu) }
        })
    }

    pub(crate) fn max_freq(self) -> u32 {
        // SAFETY: One aligned u32 of a permanent cluster, which cpufreq updates.
        unsafe {
            let field = addr_of!((*self.ptr()).max_freq);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn max_possible_freq(self) -> u32 {
        // SAFETY: As in `max_freq`.
        unsafe {
            let field = addr_of!((*self.ptr()).max_possible_freq);
            read_once::read_u32::<0>(field.cast())
        }
    }

    /// C `walt_internal_freq_limit`.
    pub(crate) fn limit(self) -> u32 {
        // SAFETY: As in `max_freq`.
        unsafe {
            let field = addr_of!((*self.ptr()).walt_internal_freq_limit);
            read_once::read_u32::<0>(field.cast())
        }
    }

    pub(crate) fn set_limit(self, value: u32) {
        // SAFETY: One aligned u32 of a permanent cluster; C stores with a plain store.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.ptr()).walt_internal_freq_limit).cast()) }
            .store(value, Relaxed);
    }

    pub(crate) fn found_ts(self) -> u64 {
        // SAFETY: One aligned u64 of a permanent cluster.
        unsafe {
            let field = addr_of!((*self.ptr()).found_ts);
            read_once::read_u64::<0>(field.cast())
        }
    }

    pub(crate) fn set_found_ts(self, value: u64) {
        // SAFETY: As in `found_ts`.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.ptr()).found_ts).cast()) }
            .store(value, Relaxed);
    }

    /// C `cluster->smart_freq_info`; `None` before smart freq initialization.
    pub(crate) fn info(self) -> Option<Info> {
        // SAFETY: Only `attach` stores the pointer: NULL or an element of default_freq_config.
        let info = unsafe { AtomicPtr::from_ptr(addr_of_mut!((*self.ptr()).smart_freq_info)) }
            .load(Relaxed);
        NonNull::new(info).map(Info)
    }

    /// C `cluster->smart_freq_info = info`.
    pub(crate) fn attach(self, info: Info) {
        // SAFETY: One aligned pointer of a permanent cluster.
        unsafe { AtomicPtr::from_ptr(addr_of_mut!((*self.ptr()).smart_freq_info)) }
            .store(info.ptr(), Relaxed);
    }
}

/// Whether smart freq is initialized (C `bool smart_freq_init_done`), which walt.c reads.
#[no_mangle]
#[link_section = ".bss"]
static mut smart_freq_init_done: bool = false;

/// The big task count that lifts the cap (C `unsigned int big_task_cnt`).
#[no_mangle]
#[link_section = ".data"]
static mut big_task_cnt: u32 = 6;

/// The smart freq state of each cluster, which `cluster->smart_freq_info` points into.
#[no_mangle]
#[link_section = ".bss"]
static mut default_freq_config: [c::smart_freq_cluster_info; CLUSTERS] = [EMPTY_INFO; CLUSTERS];

pub(crate) fn init_done() -> bool {
    // SAFETY: The flag is permanent and aligned; C reads it as a plain scalar.
    unsafe { AtomicBool::from_ptr(addr_of_mut!(smart_freq_init_done)) }.load(Relaxed)
}

pub(crate) fn set_init_done() {
    // SAFETY: As in `init_done`.
    unsafe { AtomicBool::from_ptr(addr_of_mut!(smart_freq_init_done)) }.store(true, Relaxed);
}

pub(crate) fn big_tasks() -> u32 {
    // SAFETY: A permanent aligned u32 that nothing writes after load.
    unsafe {
        let field = addr_of!(big_task_cnt);
        read_once::read_u32::<0>(field.cast())
    }
}

/// C `num_sched_clusters`.
pub(crate) fn cluster_count() -> i32 {
    // SAFETY: A permanent aligned int that WALT sets with the topology.
    unsafe {
        let field = addr_of!(c::num_sched_clusters);
        read_once::read_u32::<0>(field.cast()) as i32
    }
}

/// C `cpu_has_amu_support`.
pub(crate) fn amu() -> bool {
    // SAFETY: A permanent bool that WALT sets at initialization.
    unsafe { read_once::read_u8::<0>(addr_of!(c::cpu_has_amu_support).cast()) != 0 }
}

/// C `sched_ravg_window`.
pub(crate) fn ravg_window() -> u32 {
    // SAFETY: A permanent aligned u32 that the window change updates as one scalar.
    unsafe {
        let field = addr_of!(c::sched_ravg_window);
        read_once::read_u32::<0>(field.cast())
    }
}

/// C `oscillate_cpu`.
pub(crate) fn oscillate_cpu() -> i32 {
    // SAFETY: A permanent aligned int that thermal rotation updates as one scalar.
    unsafe {
        let field = addr_of!(c::oscillate_cpu);
        read_once::read_u32::<0>(field.cast()) as i32
    }
}

/// C `trailblazer_boost_state_ns`.
pub(crate) fn trailblazer_state() -> u64 {
    // SAFETY: A permanent aligned u64 that the window rollover updates as one scalar.
    unsafe {
        let field = addr_of!(c::trailblazer_boost_state_ns);
        read_once::read_u64::<0>(field.cast())
    }
}

/// C `prev_is_sbt`.
pub(crate) fn prev_is_sbt() -> bool {
    super::core_ctl::sbt_flag(false)
}

/// C `pipeline_in_progress()`.
pub(crate) fn pipeline_in_progress() -> bool {
    super::avg::pipeline_in_progress()
}

/// C `is_storage_boost()`.
pub(crate) fn storage_boost() -> bool {
    super::avg::boost_type() == c::STORAGE_BOOST
}

/// C `is_full_throttle_boost()`.
pub(crate) fn full_throttle_boost() -> bool {
    super::avg::boost_type() == c::FULL_THROTTLE_BOOST
}

/// C `sysctl_walt_feat(WALT_FEAT_SYNC_FREQ_CAP_BIT)`.
pub(crate) fn sync_freq_cap() -> bool {
    // SAFETY: The features sysctl is a permanent aligned u32 stored as one scalar.
    let features = unsafe { read_once::read_u32::<0>(addr_of!(c::sysctl_walt_features).cast()) };
    features & SYNC_FREQ_CAP != 0
}

fn freq_cap_slot(row: usize, id: i32) -> Option<*mut u32> {
    if row >= FREQ_CAPS || id < 0 || id as usize >= CLUSTERS {
        return None;
    }
    // SAFETY: The checked indices select one element of the permanent array.
    Some(unsafe {
        addr_of_mut!(c::freq_cap)
            .cast::<u32>()
            .add(row * CLUSTERS + id as usize)
    })
}

/// C `freq_cap[row][id]`; 0 past the array (C reads past it).
pub(crate) fn freq_cap(row: usize, id: i32) -> u32 {
    freq_cap_slot(row, id).map_or(0, |slot| {
        // SAFETY: One aligned u32 of the permanent array, updated as one scalar.
        unsafe { read_once::read_u32::<0>(slot.cast()) }
    })
}

/// C `freq_cap[row][id] = value`.
pub(crate) fn set_freq_cap(row: usize, id: i32, value: u32) {
    if let Some(slot) = freq_cap_slot(row, id) {
        // SAFETY: As in `freq_cap`; C stores with a plain store.
        unsafe { AtomicU32::from_ptr(slot) }.store(value, Relaxed);
    }
}

fn ipc_freq_levels(cluster: usize) -> Option<*mut [u32; IPC_LEVELS]> {
    match cluster {
        0 => Some(addr_of_mut!(c::sysctl_ipc_freq_levels_cluster0)),
        1 => Some(addr_of_mut!(c::sysctl_ipc_freq_levels_cluster1)),
        2 => Some(addr_of_mut!(c::sysctl_ipc_freq_levels_cluster2)),
        3 => Some(addr_of_mut!(c::sysctl_ipc_freq_levels_cluster3)),
        _ => None,
    }
}

fn ipc_levels(cluster: usize) -> Option<*mut [u32; IPC_LEVELS]> {
    match cluster {
        0 => Some(addr_of_mut!(c::sysctl_ipc_levels_cluster0)),
        1 => Some(addr_of_mut!(c::sysctl_ipc_levels_cluster1)),
        2 => Some(addr_of_mut!(c::sysctl_ipc_levels_cluster2)),
        3 => Some(addr_of_mut!(c::sysctl_ipc_levels_cluster3)),
        _ => None,
    }
}

fn legacy_levels(cluster: usize) -> Option<*mut [u32; LEGACY_REASONS * 2]> {
    match cluster {
        0 => Some(addr_of_mut!(c::sysctl_legacy_freq_levels_cluster0)),
        1 => Some(addr_of_mut!(c::sysctl_legacy_freq_levels_cluster1)),
        2 => Some(addr_of_mut!(c::sysctl_legacy_freq_levels_cluster2)),
        3 => Some(addr_of_mut!(c::sysctl_legacy_freq_levels_cluster3)),
        _ => None,
    }
}

fn set_level(array: Option<*mut [u32; IPC_LEVELS]>, index: usize, value: u32) {
    if let Some(array) = array.filter(|_| index < IPC_LEVELS) {
        // SAFETY: The checked index selects one element of the permanent sysctl array, which
        // the proc core reads under the smart freq mutex or before registration.
        unsafe { AtomicU32::from_ptr(array.cast::<u32>().add(index)) }.store(value, Relaxed);
    }
}

/// C `sysctl_ipc_freq_levels_cluster<cluster>[index] = value`.
pub(crate) fn set_ipc_freq_level(cluster: usize, index: usize, value: u32) {
    set_level(ipc_freq_levels(cluster), index, value);
}

/// C `sysctl_ipc_levels_cluster<cluster>[index] = value`.
pub(crate) fn set_ipc_level(cluster: usize, index: usize, value: u32) {
    set_level(ipc_levels(cluster), index, value);
}

/// C `sysctl_freq_cap[id] = value`.
#[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
pub(crate) fn set_fmax_cap(id: i32, value: u32) {
    if id >= 0 && (id as usize) < CLUSTERS {
        // SAFETY: The checked index selects one element of the permanent sysctl array.
        unsafe {
            AtomicU32::from_ptr(
                addr_of_mut!(c::sysctl_freq_cap)
                    .cast::<u32>()
                    .add(id as usize),
            )
        }
        .store(value, Relaxed);
    }
}

/// The cluster whose `legacy_freq_levels` entry the request is for (C compares `table->data`).
pub(crate) fn legacy_entry(request: &Request<'_>) -> Option<usize> {
    (0..CLUSTERS).find(|&id| legacy_levels(id).is_some_and(|data| data.cast() == request.data()))
}

/// The cluster whose `ipc_levels` entry the request is for.
pub(crate) fn ipc_levels_entry(request: &Request<'_>) -> Option<usize> {
    (0..CLUSTERS).find(|&id| ipc_levels(id).is_some_and(|data| data.cast() == request.data()))
}

/// The cluster whose `ipc_freq_levels` entry the request is for.
pub(crate) fn ipc_freq_entry(request: &Request<'_>) -> Option<usize> {
    (0..CLUSTERS).find(|&id| ipc_freq_levels(id).is_some_and(|data| data.cast() == request.data()))
}

/// C `per_cpu(walt_rq, cpu).util`.
pub(crate) fn util(cpu: PossibleCpu) -> u64 {
    // SAFETY: A possible CPU indexes its permanent walt_rq.
    unsafe { c::walt_sf_util(cpu.id() as i32) }
}

/// C `per_cpu(walt_rq, cpu).lrb_pipeline_start_time`.
pub(crate) fn lrb_start(cpu: PossibleCpu) -> u64 {
    // SAFETY: As in `util`.
    unsafe { c::walt_sf_lrb_start(cpu.id() as i32) }
}

/// C `per_cpu(ipc_level, cpu)`.
pub(crate) fn cpu_ipc_level(cpu: PossibleCpu) -> u32 {
    // SAFETY: A possible CPU indexes the per-CPU variable.
    unsafe { c::walt_sf_ipc_level(cpu.id() as i32) }
}

/// C `per_cpu(last_ipc_update, cpu)`.
pub(crate) fn last_ipc_update(cpu: PossibleCpu) -> u64 {
    // SAFETY: As in `cpu_ipc_level`.
    unsafe { c::walt_sf_last_ipc_update(cpu.id() as i32) }
}

/// C `per_cpu(tickless_mode, cpu) = tickless`.
pub(crate) fn set_tickless(cpu: PossibleCpu, tickless: bool) {
    // SAFETY: As in `cpu_ipc_level`.
    unsafe { c::walt_sf_set_tickless(cpu.id() as i32, tickless) };
}

/// C `per_cpu(ipc_deactivate_ns, cpu)`.
pub(crate) fn ipc_deactivate_ns(cpu: PossibleCpu) -> u64 {
    // SAFETY: As in `cpu_ipc_level`.
    unsafe { c::walt_sf_ipc_deactivate_ns(cpu.id() as i32) }
}

/// C `per_cpu(ipc_cnt, cpu)`.
pub(crate) fn ipc_cnt(cpu: PossibleCpu) -> c_ulong {
    // SAFETY: As in `cpu_ipc_level`.
    unsafe { c::walt_sf_ipc_cnt(cpu.id() as i32) }
}

/// C `arch_scale_cpu_capacity(cpu)`.
pub(crate) fn capacity(cpu: PossibleCpu) -> c_ulong {
    // SAFETY: A possible CPU indexes the per-CPU capacity.
    unsafe { c::walt_sf_cpu_capacity(cpu.id() as i32) }
}

/// C `waltgov_run_callback(cpu_rq(cpu), WALT_CPUFREQ_SMART_FREQ_BIT)`.
pub(crate) fn run_callback(cpu: PossibleCpu) {
    // SAFETY: A possible CPU's rq is permanent; the smart freq callback does not need the rq
    // lock, as in C.
    unsafe { c::walt_sf_run_callback(cpu.id() as i32) };
}

/// C `update_cpu_capacity_helper(cpu)`.
pub(crate) fn update_cpu_capacity(cpu: PossibleCpu) {
    // SAFETY: walt.c updates the capacity of a possible CPU.
    unsafe { c::update_cpu_capacity_helper(cpu.id() as i32) };
}

/// C `trace_ipc_freq(...)`.
pub(crate) fn trace_ipc_freq(
    id: i32,
    cpu: i32,
    index: i32,
    freq: u32,
    time: u64,
    deactivate_ns: u64,
    curr_cpu: i32,
    ipc_cnt: c_ulong,
) {
    // SAFETY: trace.c defines the event, which copies the scalars synchronously.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_ipc_freq(id, cpu, index, freq, time, deactivate_ns, curr_cpu, ipc_cnt)
    });
}

/// C `trace_sched_freq_uncap(...)`.
pub(crate) fn trace_freq_uncap(
    id: i32,
    nr_big: i32,
    wakeup_ctr_sum: u32,
    reasons: u32,
    active: u32,
    max_cap: c_ulong,
    max_reason: i32,
) {
    // SAFETY: trace.c defines the event, which copies the scalars synchronously.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_freq_uncap(
            id,
            nr_big,
            wakeup_ctr_sum,
            reasons,
            active,
            max_cap,
            max_reason,
        )
    });
}

/// Whether the cluster takes the LRPB reason and runs a long running pipeline boost.
///
/// # Safety
/// `cluster` is a cluster of WALT's published topology.
#[no_mangle]
pub(crate) unsafe extern "C" fn cluster_in_smart_lrpb(cluster: *mut c::walt_sched_cluster) -> bool {
    // SAFETY: The caller passes a published cluster.
    unsafe { Cluster::from_raw(cluster) }.is_some_and(crate::smart_freq::in_lrpb)
}

/// Updates the CPU capacities of every cluster whose internal frequency limit changed.
#[no_mangle]
pub(crate) extern "C" fn update_smart_freq_capacities() {
    crate::smart_freq::update_capacities();
}

/// Updates the CPU capacities of `cluster` if its internal frequency limit changed.
///
/// # Safety
/// `cluster` is a cluster of WALT's published topology.
#[no_mangle]
pub(crate) unsafe extern "C" fn update_smart_freq_capacities_one_cluster(
    cluster: *mut c::walt_sched_cluster,
) {
    // SAFETY: The caller passes a published cluster.
    if let Some(cluster) = unsafe { Cluster::from_raw(cluster) } {
        crate::smart_freq::update_capacities_one(cluster);
    }
}

/// Updates the smart freq reasons of every cluster at a window rollover.
#[no_mangle]
pub(crate) extern "C" fn smart_freq_update_reason_common(
    wallclock: u64,
    nr_big: i32,
    wakeup_ctr_sum: u32,
) {
    crate::smart_freq::update_reasons(wallclock, nr_big, wakeup_ctr_sum);
}

/// The frequency of the highest IPC level of the cluster of `curr_cpu`.
///
/// # Safety
/// `curr_cpu` is a possible CPU.
#[no_mangle]
pub(crate) unsafe extern "C" fn get_cluster_ipc_level_freq(curr_cpu: i32, time: u64) -> u32 {
    // SAFETY: The caller passes a possible CPU.
    let cpu = unsafe { PossibleCpu::new_unchecked(curr_cpu as u32) };
    crate::smart_freq::ipc_level_freq(cpu, time)
}

/// Sets up the smart freq state of every cluster for the SoC `name` (NULL: the defaults).
///
/// # Safety
/// `name` is NULL or a terminated string; WALT's initialization calls this once the topology
/// is published.
#[no_mangle]
pub(crate) unsafe extern "C" fn smart_freq_init(name: *const c_char) {
    // SAFETY: The caller passes NULL or a terminated string.
    let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name.cast()) });
    crate::smart_freq::configure(name);
}

handler!(sched_smart_freq_legacy_dump_handler, None);

handler!(sched_smart_freq_ipc_dump_handler, None);

handler!(sched_smart_freq_legacy_freq_handler, None);

#[cfg(CONFIG_LUNAR_SCHED_WALT_LEGACY_NODES)]
handler!(sched_fmax_cap_handler, Some(Parser::Int));

handler!(sched_smart_freq_ipc_levels_handler, Some(Parser::Int));

handler!(sched_smart_freq_ipc_handler, Some(Parser::Int));

// SPDX-License-Identifier: GPL-2.0-only

//! C entry points, runqueue access and storage for WALT averaging.

use super::generated::*;
use core::{
    cell::UnsafeCell,
    mem::{
        offset_of,
        size_of, //
    },
    ops::{
        Deref,
        DerefMut, //
    },
    ptr::{
        addr_of,
        addr_of_mut, //
    },
    sync::atomic::AtomicU64, //
};
use kernel::bindings::{
    self,
    ctl_table,
    raw_spinlock_t,
    tracepoint, //
};
use lunar::ffi::c_void;
use lunar::{
    cpu::{
        self,
        CpuMaskRef,
        PerCpuOffset,
        PerCpuValue,
        PossibleCpu, //
    },
    sync::IrqSaveSpinGuard,
    sysctl::capped_intvec_minmax, //
};

use crate::sched_avg;

pub(crate) use super::generated::{
    sched_avg_stats as Stats,
    CONSERVATIVE_BOOST,
    LARGE_CPU_THROTTLED_CAP_THRESH,
    TRAILBLAZER_BOOST_THRESH_IPC, //
};

const CPU_COUNT: usize = WALT_NR_CPUS as usize;
const CLUSTER_COUNT: usize = MAX_CLUSTERS as usize;
const REASON_COUNT: usize = walt_avg_abi_WALT_AVG_LEGACY_REASONS as usize;

const _: () = {
    assert!(size_of::<Stats>() == 20);
    assert!(offset_of!(Stats, nr_max) == 8);
    assert!(offset_of!(Stats, nr_scaled) == 12);
    assert!(offset_of!(Stats, nr_giant) == 16);
};

const ZERO_STATS: Stats = Stats {
    nr: 0,
    nr_misfit: 0,
    nr_max: 0,
    nr_scaled: 0,
    nr_giant: 0,
};

#[no_mangle]
static mut stats: [Stats; CPU_COUNT] = [ZERO_STATS; CPU_COUNT];

#[no_mangle]
static mut cstats_util_pct: [u32; CLUSTER_COUNT] = [0; CLUSTER_COUNT];

#[no_mangle]
static mut smart_freq_legacy_reason_hyst_ms: [[u8; CPU_COUNT]; REASON_COUNT] =
    [[0; CPU_COUNT]; REASON_COUNT];

#[no_mangle]
static mut trailblazer_boost_state_ns: u64 = 0;

pub(crate) const LEGACY_REASONS: u32 = REASON_COUNT as u32;

pub(crate) struct Samples {
    pub(crate) last_time: u64,
    pub(crate) last_cpu: i32,
    pub(crate) nr: u64,
    pub(crate) nr_max: u64,
    pub(crate) nr_product: u64,
    pub(crate) big_product: u64,
    pub(crate) giant_product: u64,
}

pub(crate) struct Hysteresis {
    pub(crate) end: AtomicU64,
    pub(crate) busy: AtomicU64,
    pub(crate) coloc: AtomicU64,
    pub(crate) coloc_busy: AtomicU64,
    pub(crate) util: AtomicU64,
    pub(crate) legacy: AtomicU64,
}

struct CpuState {
    samples: UnsafeCell<Samples>,
    hyst: Hysteresis,
}

#[link_section = ".data..percpu"]
static CPU_AVG: PerCpuValue<CpuState> = PerCpuValue::new(CpuState {
    samples: UnsafeCell::new(Samples {
        last_time: 0,
        last_cpu: 0,
        nr: 0,
        nr_max: 0,
        nr_product: 0,
        big_product: 0,
        giant_product: 0,
    }),
    hyst: Hysteresis {
        end: AtomicU64::new(0),
        busy: AtomicU64::new(0),
        coloc: AtomicU64::new(0),
        coloc_busy: AtomicU64::new(0),
        util: AtomicU64::new(0),
        legacy: AtomicU64::new(0),
    },
});

#[cfg(not(CONFIG_PREEMPT_RT))]
type SampleLock = raw_spinlock_t;

#[cfg(CONFIG_PREEMPT_RT)]
type SampleLock = bindings::spinlock_t;

pub(crate) struct LockedSamples {
    _lock: IrqSaveSpinGuard<SampleLock>,
    samples: *mut Samples,
}

impl LockedSamples {
    #[inline(always)]
    pub(crate) fn local_cpu(&self) -> i32 {
        // SAFETY: The sample lock keeps the caller on its current CPU until restore.
        unsafe { cpu::current_cpu_id() as i32 }
    }
}

impl Deref for LockedSamples {
    type Target = Samples;

    #[inline(always)]
    fn deref(&self) -> &Samples {
        // SAFETY: The guard holds the only lock protecting this slot's samples.
        unsafe { &*self.samples }
    }
}

impl DerefMut for LockedSamples {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Samples {
        // SAFETY: The guard holds the slot's lock and is exclusively borrowed.
        unsafe { &mut *self.samples }
    }
}

#[inline(always)]
unsafe fn lock_raw(lock: *mut raw_spinlock_t) -> IrqSaveSpinGuard<raw_spinlock_t> {
    #[cfg(not(any(CONFIG_INLINE_SPIN_LOCK_IRQSAVE, CONFIG_INLINE_SPIN_UNLOCK_IRQRESTORE)))]
    // SAFETY: The caller provides the initialized raw lock and obeys its ordering.
    unsafe {
        IrqSaveSpinGuard::raw(lock)
    }
    #[cfg(any(CONFIG_INLINE_SPIN_LOCK_IRQSAVE, CONFIG_INLINE_SPIN_UNLOCK_IRQRESTORE))]
    // SAFETY: The generated functions use the matching raw spinlock macros.
    unsafe {
        IrqSaveSpinGuard::acquire(lock, walt_avg_raw_spin_lock, walt_avg_raw_spin_unlock)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Cpu {
    id: u32,
    offset: PerCpuOffset,
}

impl Cpu {
    #[inline(always)]
    unsafe fn from_possible(id: u32) -> Self {
        // SAFETY: The caller obtained this CPU from a WALT rq or a boot/cluster CPU mask.
        let offset = unsafe { PossibleCpu::new_unchecked(id) }.offset();
        Self { id, offset }
    }

    #[inline(always)]
    pub(crate) fn id(self) -> u32 {
        self.id
    }

    #[inline(always)]
    pub(crate) fn lock_samples(self) -> LockedSamples {
        let lock = self.offset.ptr(addr_of_mut!(walt_avg_lock));
        // SAFETY: On !RT the raw member is at offset zero in the initialized C spinlock.
        #[cfg(not(CONFIG_PREEMPT_RT))]
        let guard = unsafe { lock_raw(lock.cast()) };
        #[cfg(CONFIG_PREEMPT_RT)]
        let guard = {
            let acquire = walt_avg_spin_lock;
            let release = walt_avg_spin_unlock;
            // SAFETY: The generated spinlock_t is initialized and the C operations match.
            unsafe { IrqSaveSpinGuard::acquire(lock, acquire, release) }
        };
        // SAFETY: The CPU has a live per-CPU copy and the guard owns its samples lock.
        let samples = unsafe { (*CPU_AVG.slot(self.offset)).samples.get() };
        LockedSamples {
            _lock: guard,
            samples,
        }
    }

    #[inline(always)]
    pub(crate) fn hyst(self) -> &'static Hysteresis {
        // SAFETY: This possible CPU's static per-CPU slot lives forever. All fields are atomic.
        unsafe { &*addr_of!((*CPU_AVG.slot(self.offset)).hyst) }
    }

    #[inline(always)]
    fn wrq(self) -> *mut walt_rq {
        self.offset.ptr(addr_of_mut!(walt_rq))
    }

    #[inline(always)]
    fn rq(self) -> *mut u8 {
        self.offset.ptr(addr_of_mut!(runqueues)).cast()
    }

    #[inline(always)]
    pub(crate) fn running(self) -> u32 {
        // SAFETY: The C scheduler caller holds this rq's lock. Bindgen supplies the field offset.
        unsafe {
            self.rq()
                .add(walt_avg_abi_WALT_AVG_RQ_NR as usize)
                .cast::<u32>()
                .read()
        }
    }

    #[inline(always)]
    pub(crate) fn capacity(self) -> u64 {
        // SAFETY: WALT's live per-CPU rq exposes this aligned scalar to unlocked readers.
        unsafe { addr_of!((*self.wrq()).cpu_capacity_orig).read_volatile() as u64 }
    }

    #[inline(always)]
    pub(crate) fn arch_capacity(self) -> u64 {
        // SAFETY: cpu_scale is the arm64 topology's live per-CPU capacity value.
        unsafe {
            self.offset
                .ptr(addr_of_mut!(bindings::cpu_scale))
                .read_volatile() as u64
        }
    }

    #[inline(always)]
    pub(crate) fn util(self) -> u64 {
        // SAFETY: WALT samples this scalar of the live rq without locking remote runqueues.
        let scaled = unsafe {
            addr_of!((*self.wrq()).walt_stats.cumulative_runnable_avg_scaled).read_volatile()
        };
        scaled.min(self.capacity())
    }

    pub(crate) fn window_util(self) -> u64 {
        // SAFETY: WALT's immutable rq CPU index selects its live per-CPU WALT extension.
        unsafe {
            let id = self
                .rq()
                .add(walt_avg_abi_WALT_AVG_RQ_CPU as usize)
                .cast::<i32>()
                .read();
            let cpu = Self::from_possible(id as u32);
            addr_of!((*cpu.wrq()).util).read_volatile()
        }
    }

    pub(crate) fn prev_window(self) -> (u64, u64) {
        // SAFETY: The rq and its raw lock are initialized. The caller holds no conflicting lock.
        unsafe {
            let _guard = lock_raw(self.rq().add(walt_avg_abi_WALT_AVG_RQ_LOCK as usize).cast());
            let wrq = self.wrq();
            let runnable = addr_of!((*wrq).prev_runnable_sum)
                .read()
                .wrapping_add(addr_of!((*wrq).grp_time.prev_runnable_sum).read());
            let divisor = addr_of!(walt_scale_demand_divisor).read_volatile() as u64;
            (sched_avg::div(runnable, divisor), self.capacity())
        }
    }

    #[inline(always)]
    pub(crate) fn is_max_cluster(self) -> bool {
        // SAFETY: The scheduler has published WALT's topology before enabling the update path.
        unsafe {
            let cluster = addr_of!((*self.wrq()).cluster).read();
            addr_of!((*cluster).id).read() == addr_of!(max_possible_cluster_id).read_volatile()
        }
    }

    pub(crate) fn reserved(self) -> bool {
        // SAFETY: walt_flags is a live bit word shared with the kernel bit operations.
        unsafe { addr_of!((*self.wrq()).walt_flags).read_volatile() & (1 << CPU_RESERVED) != 0 }
    }

    #[inline(always)]
    pub(crate) fn big(self) -> u64 {
        // SAFETY: The C accessor accepts this possible CPU, including an offline slot.
        unsafe { walt_big_tasks(self.id as i32) as u64 }
    }

    #[inline(always)]
    pub(crate) fn giant(self) -> u64 {
        // SAFETY: The C accessor accepts this possible CPU, including an offline slot.
        unsafe { walt_giant_tasks(self.id as i32) as u64 }
    }

    pub(crate) fn trailblazer(self) -> bool {
        // SAFETY: The C accessor accepts this possible CPU, including an offline slot.
        unsafe { walt_trailblazer_tasks(self.id as i32) != 0 }
    }

    pub(crate) fn ipc(self) -> u64 {
        // SAFETY: ipc_cnt is a live per-CPU unsigned long sampled without holding the rq lock.
        unsafe { self.offset.ptr(addr_of_mut!(ipc_cnt)).read_volatile() as u64 }
    }

    pub(crate) fn store_stats(self, value: Stats) {
        // SAFETY: WALT supports these fixed CPU slots and its reader serializes avg snapshots.
        unsafe {
            addr_of_mut!(stats)
                .cast::<Stats>()
                .add(self.id as usize)
                .write(value)
        };
    }

    pub(crate) fn legacy_ms(self, reason: u32) -> u8 {
        // SAFETY: The reason loop and WALT's topology bound both indices. This is a scalar load.
        unsafe {
            addr_of!(smart_freq_legacy_reason_hyst_ms)
                .cast::<[u8; CPU_COUNT]>()
                .add(reason as usize)
                .cast::<u8>()
                .add(self.id as usize)
                .read_volatile()
        }
    }
}

#[inline(always)]
pub(crate) fn possible() -> impl Iterator<Item = Cpu> {
    CpuMaskRef::possible().iter().map(|id| {
        // SAFETY: The bit was set in the boot-time possible mask.
        unsafe { Cpu::from_possible(id) }
    })
}

#[inline(always)]
pub(crate) fn largest_mask() -> CpuMaskRef<'static> {
    // SAFETY: The first row and all populated masks are stable after WALT publishes topology.
    unsafe {
        let last = addr_of!(num_sched_clusters).read().wrapping_sub(1);
        CpuMaskRef::from_raw(addr_of!(cpu_array).read().read().offset(last as isize))
    }
}

pub(crate) fn largest_capacity() -> u64 {
    largest_mask().iter().next().map_or(0, |id| {
        // SAFETY: The topology masks contain only possible CPUs.
        unsafe { Cpu::from_possible(id) }.capacity()
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Cluster(*mut walt_sched_cluster);

impl Cluster {
    pub(super) fn as_ptr(&self) -> *mut walt_sched_cluster {
        self.0
    }

    pub(crate) fn cpus(&self) -> impl Iterator<Item = Cpu> + '_ {
        self.mask().iter().map(|id| {
            // SAFETY: WALT's cluster masks only contain possible CPUs.
            unsafe { Cpu::from_possible(id) }
        })
    }

    fn mask(&self) -> CpuMaskRef<'_> {
        // SAFETY: A live cluster's topology mask is immutable after registration.
        unsafe { CpuMaskRef::from_raw(addr_of!((*self.0).cpus)) }
    }

    pub(crate) fn cpu_count(&self) -> u32 {
        self.mask().weight()
    }

    pub(crate) fn id(&self) -> u32 {
        // SAFETY: The cluster and its topology remain live for all WALT callers.
        unsafe { addr_of!((*self.0).id).read() as u32 }
    }

    pub(crate) fn active_reasons(&self) -> u32 {
        // SAFETY: The initialized frequency-info pointer remains live and its reason is scalar.
        unsafe {
            let info = addr_of!((*self.0).smart_freq_info).read();
            addr_of!((*info).cluster_active_reason).read_volatile()
        }
    }

    pub(crate) fn set_util_pct(&self, value: u32) {
        // SAFETY: The initialized WALT cluster table contains at most MAX_CLUSTERS entries.
        unsafe {
            addr_of_mut!(cstats_util_pct)
                .cast::<u32>()
                .add(self.id() as usize)
                .write_volatile(value)
        };
    }

    fn util_pct(&self) -> u32 {
        let id = self.id() as usize;
        if id >= CLUSTER_COUNT {
            return 0;
        }
        // SAFETY: The checked ID indexes the permanent C-visible cluster stats array.
        unsafe {
            addr_of!(cstats_util_pct)
                .cast::<u32>()
                .add(id)
                .read_volatile()
        }
    }
}

pub(crate) fn clusters() -> impl Iterator<Item = Cluster> {
    let head = addr_of_mut!(cluster_head);
    let mut link = head;
    core::iter::from_fn(move || {
        // SAFETY: The same published RCU cluster list as for_each_sched_cluster is live
        // throughout the serialized poll. Its links are sampled before visiting each cluster.
        unsafe {
            link = addr_of!((*link).next).read_volatile();
            (link != head).then(|| {
                Cluster(
                    link.cast::<u8>()
                        .sub(offset_of!(walt_sched_cluster, list))
                        .cast(),
                )
            })
        }
    })
}

macro_rules! read_global {
    ($name:ident) => {{
        // SAFETY: Each selected WALT symbol is a live aligned C scalar sampled without borrowing.
        unsafe { addr_of!($name).read_volatile() }
    }};
}

#[inline(always)]
pub(crate) fn quiet() -> bool {
    read_global!(walt_quiet_state)
}

pub(crate) fn disabled() -> bool {
    read_global!(walt_disabled)
}

#[inline(always)]
pub(crate) fn obet() -> bool {
    read_global!(is_obet)
}

#[inline(always)]
pub(crate) fn boost_type() -> u32 {
    read_global!(sched_boost_type)
}

#[inline(always)]
pub(crate) fn pipeline_in_progress() -> bool {
    boost_type() == 0
        && (read_global!(pipeline_nr) != 0
            || ((read_global!(sysctl_sched_heavy_nr) != 0
                || read_global!(sysctl_sched_pipeline_util_thres) != 0)
                && read_global!(have_heavy_list) != 0))
}

pub(crate) fn coloc_max_ms() -> u64 {
    u64::from(read_global!(sysctl_sched_coloc_busy_hyst_max_ms))
}

pub(crate) fn rtgb_active() -> bool {
    // SAFETY: The WALT accessor requires no additional lock.
    unsafe { is_rtgb_active() }
}

pub(crate) fn rtgb_active_time() -> u64 {
    // SAFETY: The WALT accessor requires no additional lock.
    unsafe { get_rtgb_active_time() }
}

pub(crate) fn busy_for(cpu: Cpu) -> u64 {
    if read_global!(sysctl_sched_busy_hyst_enable_cpus) & 1u32.wrapping_shl(cpu.id) != 0 {
        u64::from(read_global!(sysctl_sched_busy_hyst))
    } else {
        0
    }
}

pub(crate) fn coloc_for(cpu: Cpu, active: bool) -> u64 {
    if read_global!(sysctl_sched_coloc_busy_hyst_enable_cpus) & 1u32.wrapping_shl(cpu.id) != 0
        && active
    {
        // SAFETY: WALT bounds CPU indices to its fixed sysctl arrays.
        unsafe {
            u64::from(
                addr_of!(sysctl_sched_coloc_busy_hyst_cpu)
                    .cast::<u32>()
                    .add(cpu.id as usize)
                    .read_volatile(),
            )
        }
    } else {
        0
    }
}

pub(crate) fn coloc_busy_pct(cpu: Cpu) -> u64 {
    // SAFETY: WALT bounds CPU indices to its fixed sysctl arrays.
    unsafe {
        u64::from(
            addr_of!(sysctl_sched_coloc_busy_hyst_cpu_busy_pct)
                .cast::<u32>()
                .add(cpu.id as usize)
                .read_volatile(),
        )
    }
}

pub(crate) fn util_for(cpu: Cpu) -> u64 {
    if read_global!(sysctl_sched_util_busy_hyst_enable_cpus) & 1u32.wrapping_shl(cpu.id) != 0 {
        // SAFETY: WALT bounds CPU indices to its fixed sysctl arrays.
        unsafe {
            u64::from(
                addr_of!(sysctl_sched_util_busy_hyst_cpu)
                    .cast::<u32>()
                    .add(cpu.id as usize)
                    .read_volatile(),
            )
        }
    } else {
        0
    }
}

#[inline(always)]
pub(crate) fn util_threshold(cpu: Cpu) -> u64 {
    // SAFETY: WALT bounds CPU indices to its fixed sysctl arrays.
    unsafe {
        u64::from(
            addr_of!(sysctl_sched_util_busy_hyst_cpu_util)
                .cast::<u32>()
                .add(cpu.id as usize)
                .read_volatile(),
        )
    }
}

pub(crate) fn set_trailblazer(now: u64) {
    // SAFETY: This is a single scalar store to the C-visible WALT timestamp.
    unsafe { addr_of_mut!(trailblazer_boost_state_ns).write_volatile(now) };
}

#[inline(always)]
pub(crate) fn clock() -> u64 {
    // SAFETY: The scheduler clock can be sampled in this context without another lock.
    unsafe { sched_clock() }
}

pub(crate) fn clock_backwards(cpu: Cpu, now: u64, last: u64, last_cpu: i32) {
    // SAFETY: This is the WALT scheduler diagnostic taking only scalar arguments.
    unsafe { walt_avg_clock_backwards(cpu.id as i32, now, last, last_cpu) };
}

#[cfg(CONFIG_TRACEPOINTS)]
extern "C" {
    static __tracepoint_sched_get_nr_running_avg: tracepoint;
    static __tracepoint_sched_busy_hyst_time: tracepoint;
}

pub(crate) fn trace_avg(cpu: Cpu, value: Stats, boost: bool) {
    #[cfg(CONFIG_TRACEPOINTS)]
    // SAFETY: trace.c defines this C event and the original poll calls it under nr_lock.
    unsafe {
        if cfg!(CONFIG_LOCKDEP)
            || kernel::jump_label::static_branch_unlikely!(
                __tracepoint_sched_get_nr_running_avg,
                tracepoint,
                key
            )
        {
            rust_do_trace_sched_get_nr_running_avg(
                cpu.id as i32,
                value.nr,
                value.nr_misfit,
                value.nr_max,
                value.nr_scaled,
                value.nr_giant,
                boost,
            );
        }
    }
}

#[inline(always)]
pub(crate) fn trace_hyst(
    cpu: Cpu,
    time: u64,
    nr: u64,
    times: impl FnOnce() -> (u64, u64, u64, u64),
) {
    #[cfg(CONFIG_TRACEPOINTS)]
    // SAFETY: trace.c defines this C event. The caller holds the sample lock as in C.
    unsafe {
        if cfg!(CONFIG_LOCKDEP)
            || kernel::jump_label::static_branch_unlikely!(
                __tracepoint_sched_busy_hyst_time,
                tracepoint,
                key
            )
        {
            let (busy, coloc, util, legacy) = times();
            rust_do_trace_sched_busy_hyst_time(
                cpu.id as i32,
                time,
                nr as usize,
                cpu.util() as usize,
                busy,
                coloc,
                util,
                legacy,
            );
        }
    }
}

/// # Safety
/// The scheduler must pass the possible WALT CPU of its locked rq.
#[no_mangle]
pub(crate) unsafe extern "C" fn sched_update_nr_prod(cpu: i32, enq: i32) {
    if quiet() {
        return;
    }
    // SAFETY: walt.c uses its locked, initialized rq's WALT CPU index.
    sched_avg::update_nr_prod(unsafe { Cpu::from_possible(cpu as u32) }, enq);
}

lunar::export! {
    fn sched_get_nr_running_avg() -> *mut Stats => poll_stats;
}

lunar::export! {
    unsafe fn sched_lpm_disallowed_time(cpu: i32, timeout: *mut u64) -> i32 => lpm_disallowed_time;
}

fn poll_stats() -> *mut Stats {
    if sched_avg::poll() {
        addr_of_mut!(stats).cast()
    } else {
        core::ptr::null_mut()
    }
}

unsafe fn lpm_disallowed_time(cpu: i32, timeout: *mut u64) -> i32 {
    // SAFETY: The C caller passes a possible CPU and writable timeout storage.
    unsafe {
        let (result, delay) = sched_avg::lpm_disallowed_time(Cpu::from_possible(cpu as u32));
        if let Some(delay) = delay {
            timeout.write(delay);
        }
        result
    }
}

/// # Safety
/// `cluster` is a live initialized WALT cluster.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_avg_cluster_util_rust(
    cluster: *mut walt_sched_cluster,
) -> u32 {
    Cluster(cluster).util_pct()
}

/// # Safety
/// The caller supplies a possible WALT CPU and follows rq lock ordering.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_avg_cpu_util_rust(cpu: i32) -> u32 {
    // SAFETY: The C caller supplies the possible WALT CPU used by the original routine.
    sched_avg::cpu_util_pct(unsafe { Cpu::from_possible(cpu as u32) })
}

#[no_mangle]
pub(crate) extern "C" fn walt_avg_update_hyst_rust() {
    sched_avg::update_hyst_times();
}

/// # Safety
/// The proc sysctl core must supply the valid table and exclusive parser arguments.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_avg_busy_hyst_rust(
    table: *const ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
) -> i32 {
    let max_bytes = CpuMaskRef::possible().weight() as usize * core::mem::size_of::<u32>();
    // SAFETY: The caller supplies the sysctl core's arguments. The possible count bounds maxlen.
    let result = unsafe { capped_intvec_minmax(table, write, buffer, len, pos, max_bytes) };
    if result == 0 && write != 0 && !quiet() {
        sched_avg::update_hyst_times();
    }
    result
}

/// # Safety
/// The caller supplies a live cluster with initialized smart-frequency state.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_avg_legacy_hyst_rust(cluster: *mut walt_sched_cluster) {
    sched_avg::update_legacy_hyst(Cluster(cluster));
}

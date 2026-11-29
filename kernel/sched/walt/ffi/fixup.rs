// SPDX-License-Identifier: GPL-2.0-only

//! Typed views of WALT's task slots, sysctls, yield counters and restricted hooks.
//!
//! Relaxed loads of shared C state serve as once-style samples in the kernel memory model.
//! C writers still use plain stores, so races can yield stale or torn samples as they could
//! with the original plain C loads.

use super::generated;
use core::{
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::{
        addr_of,
        addr_of_mut, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicI32,
        AtomicU32,
        AtomicU64,
        AtomicU8,
        Ordering::Relaxed, //
    }, //
};
use kernel::{
    bindings,
    task::Task, //
};
use lunar::ffi::{
    c_long,
    c_ulong,
    c_void, //
};
use lunar::{
    cpu::{
        PerCpuValue,
        PossibleCpu, //
    },
    module_param::Scalar,
    sync::aref::ARef,
    task, //
};

#[cfg(CONFIG_TRACEPOINTS)]
extern "C" {
    static __tracepoint_walt_account_yields: bindings::tracepoint;
}

pub(crate) use lunar::time::delay::sleep_interruptible_us as sleep_interruptible;

pub(crate) const LIB_PATH_LENGTH: usize = generated::LIB_PATH_LENGTH as usize;
pub(crate) const LIB_UPDATE_CNT_MAX: u8 = generated::LIB_UPDATE_CNT_MAX as u8;
pub(crate) const WINDOW_NS: u64 = generated::YIELD_WINDOW_SIZE_NSEC as u64;
pub(crate) const GRACE_NS: u64 = generated::YIELD_GRACE_PERIOD_NSEC as u64;
pub(crate) const WAKE_THRESHOLD: u32 = generated::FORCE_MAX_YIELD_CNT_GLOBAL_THR_DEFAULT;
pub(crate) const SLEEP_THRESHOLD: u32 = generated::FORCE_MAX_YIELD_SLEEP_CNT_GLOBAL_THR;
pub(crate) const MIN_WINDOWS: u8 = generated::FORCE_MIN_CONTIGUOUS_YIELDING_WINDOW as u8;
pub(crate) const SLEEP_USEC: u64 = generated::YIELD_SLEEP_TIME_USEC as u64;
pub(crate) const MAX_TASK_COUNT: u8 = generated::MAX_YIELD_CNT_PER_TASK_THR as u8;
pub(crate) const COUNT_MASK: u8 = generated::YIELD_CNT_MASK as u8;
pub(crate) const INDUCED_SLEEP: u8 = 1 << 7;
pub(crate) const MIN_INTERVAL: u64 = generated::MIN_FRAME_YIELD_INTERVAL_NSEC as u64;
pub(crate) const HEADROOM: u64 = generated::YIELD_SLEEP_HEADROOM as u64;
pub(crate) const RAVG_8MS: u32 = generated::SCHED_RAVG_8MS_WINDOW;
pub(crate) const RAVG_12MS: u32 = generated::SCHED_RAVG_12MS_WINDOW;
pub(crate) const RAVG_16MS: u32 = generated::SCHED_RAVG_16MS_WINDOW;
pub(crate) const FRAME_120: u64 = generated::FRAME120_WINDOW_NSEC as u64;
pub(crate) const FRAME_90: u64 = generated::FRAME90_WINDOW_NSEC as u64;
pub(crate) const FRAME_60: u64 = generated::FRAME60_WINDOW_NSEC as u64;

#[no_mangle]
static cpuinfo_max_freq_cached: AtomicU32 = AtomicU32::new(0);

#[repr(transparent)]
pub(crate) struct LibKnob([AtomicU8; LIB_PATH_LENGTH]);

impl LibKnob {
    const fn new() -> Self {
        Self([const { AtomicU8::new(0) }; LIB_PATH_LENGTH])
    }

    pub(super) const fn sysctl_ptr(&self) -> *mut u8 {
        self.0.as_ptr().cast_mut().cast()
    }

    /// Samples the first byte of the C sysctl string with a relaxed load. The C writer
    /// uses plain stores, so this can see a stale value as in the original plain read.
    pub(crate) fn configured(&self) -> bool {
        self.0.first().is_some_and(|first| first.load(Relaxed) != 0)
    }

    /// Copies `sched_lib_name` or `sched_lib_task` with relaxed byte loads. The C
    /// sysctl writers use plain stores. Like the original plain reads, the copy can
    /// race with those stores and contain stale bytes or a mix of updates.
    pub(crate) fn copy_to<'a>(&self, output: &'a mut [u8; LIB_PATH_LENGTH]) -> &'a [u8] {
        let mut length = 0;
        for (dest, byte) in output
            .iter_mut()
            .zip(self.0.iter())
            .take(LIB_PATH_LENGTH - 1)
        {
            let byte = byte.load(Relaxed);
            if byte == 0 {
                break;
            }
            *dest = byte;
            length += 1;
        }
        output.get(..length).unwrap_or_default()
    }
}

#[no_mangle]
static sched_lib_name: LibKnob = LibKnob::new();

#[no_mangle]
static sched_lib_task: LibKnob = LibKnob::new();

pub(crate) static LIB_NAME: &LibKnob = &sched_lib_name;
pub(crate) static LIB_TASK: &LibKnob = &sched_lib_task;

#[no_mangle]
pub(super) static sched_lib_mask_force: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
static contiguous_yielding_windows: AtomicU8 = AtomicU8::new(0);

#[no_mangle]
static total_yield_cnt: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
static total_sleep_cnt: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
static frame_size_ns: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
#[link_section = ".data..percpu"]
static walt_yield_to_sleep: PerCpuValue<AtomicU32> = PerCpuValue::new(AtomicU32::new(0));

static WINDOW_START: AtomicU64 = AtomicU64::new(0);

/// Samples the frequency with a relaxed load while C publishes it with plain stores.
/// A stale sample is tolerated as with the original plain read.
pub(crate) fn cached_freq() -> u32 {
    cpuinfo_max_freq_cached.load(Relaxed)
}

/// Samples the C sysctl mask with a relaxed load. The writer uses plain stores and
/// the original plain read could also see a stale value.
pub(crate) fn mask_force() -> u32 {
    sched_lib_mask_force.load(Relaxed)
}

#[inline(always)]
pub(crate) fn window_start() -> u64 {
    WINDOW_START.load(Relaxed)
}

#[inline(always)]
pub(crate) fn yield_count() -> u32 {
    total_yield_cnt.load(Relaxed)
}

#[inline(always)]
pub(crate) fn count_yield() {
    total_yield_cnt.store(yield_count().wrapping_add(1), Relaxed);
}

#[inline(always)]
pub(crate) fn sleep_count() -> u32 {
    total_sleep_cnt.load(Relaxed)
}

pub(crate) fn count_sleep() {
    total_sleep_cnt.store(sleep_count().wrapping_add(1), Relaxed);
}

#[inline(always)]
pub(crate) fn contiguous_windows() -> u8 {
    contiguous_yielding_windows.load(Relaxed)
}

#[inline(always)]
pub(crate) fn set_contiguous_windows(value: u8) {
    contiguous_yielding_windows.store(value, Relaxed);
}

/// Samples the frame size with a relaxed load.
pub(crate) fn frame_size() -> u64 {
    frame_size_ns.load(Relaxed)
}

pub(crate) fn set_frame_size(value: u64) {
    frame_size_ns.store(value, Relaxed);
}

#[inline(always)]
pub(crate) fn rollover(wallclock: u64) {
    WINDOW_START.store(wallclock, Relaxed);
    total_yield_cnt.store(0, Relaxed);
    total_sleep_cnt.store(0, Relaxed);
}

fn sleep_slot(cpu: PossibleCpu) -> &'static AtomicU32 {
    // SAFETY: The possible CPU selects its permanent initialized counter.
    unsafe { &*walt_yield_to_sleep.slot(cpu.offset()) }
}

pub(crate) fn yield_to_sleep(cpu: u32) -> u32 {
    PossibleCpu::new(cpu).map_or(0, |cpu| sleep_slot(cpu).load(Relaxed))
}

pub(crate) fn count_yield_to_sleep() {
    // SAFETY: This samples the current CPU as raw_smp_processor_id did in the yield hook.
    let cpu = unsafe { PossibleCpu::new_unchecked(generated::walt_yield_cpu() as u32) };
    let counter = sleep_slot(cpu);
    counter.store(counter.load(Relaxed).wrapping_add(1), Relaxed);
}

pub(crate) fn lib_capacity() -> i32 {
    // SAFETY: The capacity has permanent C storage and is read with a plain load,
    // matching the original read of the value set by the C configuration code.
    unsafe { i32::read(addr_of!(generated::soc_sched_lib_name_capacity)) }
}

pub(crate) fn lib_update_count() -> u8 {
    // SAFETY: The resident generation counter is shared with the sysctl writer using relaxed
    // accesses. Each byte is aligned for AtomicU8.
    unsafe { AtomicU8::from_ptr(addr_of_mut!(generated::lib_update_cnt)) }.load(Relaxed)
}

#[inline(always)]
pub(crate) fn force_yielder() -> bool {
    // SAFETY: This sysctl has permanent, aligned C storage. C updates it with plain
    // stores. The relaxed sample can race and see a stale value as in the original.
    unsafe { AtomicU32::from_ptr(addr_of_mut!(generated::sysctl_force_frequent_yielder)) }
        .load(Relaxed)
        != 0
}

pub(crate) fn ravg_window() -> u32 {
    // SAFETY: C stores the window size with plain accesses to permanent storage.
    // This plain load can see a stale value, as could the original C read.
    unsafe { u32::read(addr_of!(generated::sched_ravg_window)) }
}

#[inline(always)]
pub(crate) fn disabled() -> bool {
    // SAFETY: The C bool has the layout and validity of AtomicBool. C uses plain
    // stores. The relaxed sample can see a stale value as in the original plain read.
    unsafe { AtomicBool::from_ptr(addr_of_mut!(generated::walt_disabled)) }.load(Relaxed)
}

#[inline(always)]
fn pipeline_configured() -> bool {
    // SAFETY: Both sysctls have permanent, aligned C storage and plain C writers.
    // The relaxed loads tolerate stale or mixed samples as the original plain reads did.
    unsafe {
        AtomicU32::from_ptr(addr_of_mut!(generated::sysctl_sched_heavy_nr)).load(Relaxed) != 0
            || AtomicU32::from_ptr(addr_of_mut!(generated::sysctl_sched_pipeline_util_thres))
                .load(Relaxed)
                != 0
    }
}

#[inline(always)]
pub(crate) fn pipeline_in_progress() -> bool {
    // SAFETY: These scalars have permanent, aligned C storage and plain C writers.
    // The relaxed loads tolerate stale or mixed samples as the original plain reads did.
    unsafe {
        AtomicU32::from_ptr(addr_of_mut!(generated::sched_boost_type)).load(Relaxed) == 0
            && (AtomicI32::from_ptr(addr_of_mut!(generated::pipeline_nr)).load(Relaxed) != 0
                || (pipeline_configured()
                    && AtomicI32::from_ptr(addr_of_mut!(generated::have_heavy_list)).load(Relaxed)
                        != 0))
    }
}

pub(crate) fn keeps_pipeline_capacity(cpu: i32) -> bool {
    // SAFETY: The cpumask index is the CPU supplied by the topology sysfs hook.
    pipeline_configured() && unsafe { generated::walt_pipeline_cpu(cpu) }
}

#[inline(always)]
pub(crate) fn any_large_above_util_threshold(threshold: u64) -> bool {
    // SAFETY: Account_yields runs after WALT initializes the cluster topology.
    unsafe { generated::walt_high_util(threshold as usize) }
}

#[inline(always)]
pub(crate) fn trace_account_yields(
    wallclock: u64,
    start: u64,
    windows: u8,
    yields: u32,
    wake: u32,
    sleeps: u32,
    sleep: u32,
) {
    #[cfg(CONFIG_TRACEPOINTS)]
    // SAFETY: This is the original C event with the same argument widths and call context.
    unsafe {
        if cfg!(CONFIG_LOCKDEP)
            || kernel::jump_label::static_branch_unlikely!(
                __tracepoint_walt_account_yields,
                bindings::tracepoint,
                key
            )
        {
            generated::rust_do_trace_walt_account_yields(
                wallclock, start, windows, yields, wake, sleeps, sleep,
            );
        }
    }
    #[cfg(not(CONFIG_TRACEPOINTS))]
    let _ = (wallclock, start, windows, yields, wake, sleeps, sleep);
}

pub(crate) fn terminated(bytes: &[u8]) -> &[u8] {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    bytes.get(..end).unwrap_or_default()
}

pub(crate) fn current_comm() -> [u8; bindings::TASK_COMM_LEN as usize] {
    let mut comm = [0; bindings::TASK_COMM_LEN as usize];
    let task = Task::current_raw();
    // SAFETY: The current task remains live and its comm slots each hold a C char.
    // C renames tasks with plain writes. The relaxed byte loads can race and return
    // a stale or torn name, as with the original plain reads.
    unsafe {
        let src = addr_of!((*task).comm).cast::<u8>();
        for (index, byte) in comm.iter_mut().enumerate() {
            *byte = AtomicU8::from_ptr(src.add(index).cast_mut()).load(Relaxed);
            if *byte == 0 {
                break;
            }
        }
    }
    comm
}

struct TaskSlot<'a>(*mut generated::walt_task_struct, PhantomData<&'a Task>);

impl<'a> TaskSlot<'a> {
    #[inline(always)]
    fn new(task: &'a Task) -> Self {
        // SAFETY: WALT uses the task's own vendor area, which lives as long as the task.
        let slot = unsafe { generated::walt_vendor_task(task.as_ptr()).cast() };
        Self(slot, PhantomData)
    }
}

macro_rules! field {
    ($slot:expr, $field:ident, $ty:ty) => {{
        // SAFETY: This task slot is live and each listed integer field has its atomic alignment.
        // Where C accesses these fields it uses plain loads and stores. The relaxed accesses retain
        // the original's tolerance of stale values where they race with C updates.
        unsafe { <$ty>::from_ptr(addr_of_mut!((*$slot.0).$field)) }
    }};
}

pub(crate) struct TaskRef(ARef<Task>);

impl TaskRef {
    pub(crate) fn lookup_current_pid() -> Option<Self> {
        task::get_by_vpid_or_current(task::current_pid()).map(Self)
    }

    pub(crate) fn lib_state(&self) -> u8 {
        field!(TaskSlot::new(&self.0), lib_app_state, AtomicU8).load(Relaxed)
    }

    pub(crate) fn set_lib_state(&self, value: u8) {
        field!(TaskSlot::new(&self.0), lib_app_state, AtomicU8).store(value, Relaxed);
    }

    pub(crate) fn executable_paths(&self, matches: impl FnMut(&[u8]) -> bool) -> bool {
        lunar::mm::any_executable_path::<LIB_PATH_LENGTH>(&self.0, matches)
    }
}

pub(crate) struct YieldTask<'a> {
    task: &'a Task,
    slot: TaskSlot<'a>,
}

impl YieldTask<'_> {
    #[inline(always)]
    pub(crate) fn pipeline_low_latency(&self) -> bool {
        field!(self.slot, low_latency, AtomicU8).load(Relaxed)
            & generated::walt_fixup_abi_WALT_FIXUP_PIPELINE_LOW_LATENCY as u8
            != 0
    }

    #[inline(always)]
    pub(crate) fn count(&self) -> u8 {
        field!(self.slot, yield_state, AtomicU8).load(Relaxed)
    }

    #[inline(always)]
    pub(crate) fn set_count(&self, value: u8) {
        field!(self.slot, yield_state, AtomicU8).store(value, Relaxed);
    }

    pub(crate) fn timestamp(&self) -> u64 {
        field!(self.slot, yield_ts, AtomicU64).load(Relaxed)
    }

    pub(crate) fn set_timestamp(&self, timestamp: u64) {
        field!(self.slot, yield_ts, AtomicU64).store(timestamp, Relaxed);
    }

    pub(crate) fn sleep_budget(&self) -> u64 {
        field!(self.slot, yield_total_sleep_usec, AtomicU64).load(Relaxed)
    }

    pub(crate) fn set_sleep_budget(&self, budget: u64) {
        field!(self.slot, yield_total_sleep_usec, AtomicU64).store(budget, Relaxed);
    }

    pub(crate) fn update_rq_clock_if_forced(&self) -> Option<u64> {
        let mut flags = MaybeUninit::<generated::rq_flags>::uninit();
        // SAFETY: The original hook uses the current task's rq. The matching IRQ/pin helpers
        // initialize and consume the same flags. The volatile clock sample is taken after
        // unlocking and can see a stale value from the plain C writer, as in the original.
        unsafe {
            let rq = generated::walt_rq_of(self.task.as_ptr());
            if !force_yielder() {
                return None;
            }
            generated::walt_lock_yield_rq(rq, flags.as_mut_ptr());
            generated::update_rq_clock(rq);
            generated::walt_unlock_yield_rq(rq, flags.as_mut_ptr());
            let clock = rq
                .cast::<u8>()
                .add(generated::walt_fixup_abi_WALT_FIXUP_RQ_CLOCK as usize);
            Some(clock.cast::<u64>().read_volatile())
        }
    }
}

#[no_mangle]
extern "C" fn is_sched_lib_task() -> bool {
    crate::fixup::is_sched_lib_task()
}

#[no_mangle]
extern "C" fn account_yields(wallclock: u64) {
    crate::fixup::account_yields(wallclock);
}

#[no_mangle]
extern "C" fn walt_show_max_freq_rust(
    _unused: *mut c_void,
    policy: *mut bindings::cpufreq_policy,
    frequency: *mut u32,
) {
    // SAFETY: The hook provides a live policy and an exclusive output pointing to the sysfs value.
    unsafe {
        let cpu = policy
            .cast::<u8>()
            .add(generated::walt_cpufreq_abi_WALT_POLICY_CPU as usize)
            .cast::<u32>()
            .read_volatile();
        if let Some(value) = crate::fixup::max_freq(cpu) {
            frequency.write(value);
        }
    }
}

#[no_mangle]
extern "C" fn walt_cpu_capacity_show_rust(_unused: *mut c_void, capacity: *mut c_ulong, cpu: i32) {
    if let Some(value) = crate::fixup::capacity(cpu) {
        // SAFETY: The topology sysfs caller grants exclusive access to its capacity output.
        unsafe { capacity.write(value) };
    }
}

#[no_mangle]
extern "C" fn walt_do_sched_yield_before(_unused: *mut c_void, skip: *mut c_long) {
    if disabled() {
        return;
    }
    let current = kernel::current!();
    let task = &**current;
    // SAFETY: The scheduler's yield hook retains the current task throughout the call.
    if !unsafe { generated::walt_task_is_fair(task.as_ptr()) } {
        return;
    }
    let task = YieldTask {
        task,
        slot: TaskSlot::new(task),
    };
    // SAFETY: The yield hook supplies an exclusive in/out long for the duration of the call.
    crate::fixup::before_yield(&task, unsafe { &mut *skip });
}

#[no_mangle]
extern "C" fn walt_fixup_init() {
    // SAFETY: Initialization registers these builtin probes for the lifetime of each hook.
    unsafe {
        generated::walt_register_max_freq(Some(generated::android_rvh_show_max_freq));
        generated::walt_register_capacity(Some(generated::android_rvh_cpu_capacity_show));
        generated::walt_register_before_yield(Some(walt_do_sched_yield_before));
    }
}

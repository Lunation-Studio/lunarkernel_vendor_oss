// SPDX-License-Identifier: GPL-2.0-only

//! Scheduler state, trace events and external hooks used by the governor.

use super::*;
use lunar::sync::read_once;

#[cfg(CONFIG_TRACEPOINTS)]
extern "C" {
    static __tracepoint_waltgov_util_update: bindings::tracepoint;
    static __tracepoint_waltgov_next_freq: bindings::tracepoint;
}

macro_rules! trace_enabled {
    ($key:ident) => {{
        #[cfg(CONFIG_TRACEPOINTS)]
        {
            cfg!(CONFIG_LOCKDEP)
                || kernel::jump_label::static_branch_unlikely!($key, bindings::tracepoint, key)
        }
        #[cfg(not(CONFIG_TRACEPOINTS))]
        false
    }};
}

macro_rules! constants {
    ($($name:ident => $abi:ident),+ $(,)?) => { $(pub(crate) const $name: u32 = raw::$abi as u32;)+ };
}

constants!(
    WALT_CPUFREQ_ROLLOVER_BIT => walt_gov_abi_ABI_WALT_CPUFREQ_ROLLOVER_BIT,
    WALT_CPUFREQ_PL_BIT => walt_gov_abi_ABI_WALT_CPUFREQ_PL_BIT,
    WALT_CPUFREQ_CONTINUE_BIT => walt_gov_abi_ABI_WALT_CPUFREQ_CONTINUE_BIT,

    WALT_CPUFREQ_SMART_FREQ_BIT => walt_gov_abi_ABI_WALT_CPUFREQ_SMART_FREQ_BIT,
    WALT_CPUFREQ_UCLAMP_BIT => walt_gov_abi_ABI_WALT_CPUFREQ_UCLAMP_BIT,

    CPUFREQ_REASON_PL_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_PL_BIT,
    CPUFREQ_REASON_EARLY_DET_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_EARLY_DET_BIT,
    CPUFREQ_REASON_RTG_BOOST_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_RTG_BOOST_BIT,

    CPUFREQ_REASON_HISPEED_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_HISPEED_BIT,
    CPUFREQ_REASON_NWD_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_NWD_BIT,
    CPUFREQ_REASON_ADAPTIVE_LOW_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_ADAPTIVE_LOW_BIT,

    CPUFREQ_REASON_ADAPTIVE_HIGH_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_ADAPTIVE_HIGH_BIT,
    CPUFREQ_REASON_SMART_FREQ_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_SMART_FREQ_BIT,

    CPUFREQ_REASON_HIGH_PERF_CAP_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_HIGH_PERF_CAP_BIT,
    CPUFREQ_REASON_PARTIAL_HALT_CAP_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_PARTIAL_HALT_CAP_BIT,

    CPUFREQ_REASON_TRAILBLAZER_STATE_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_TRAILBLAZER_STATE_BIT,
    CPUFREQ_REASON_ADAPTIVE_LVL_1_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_ADAPTIVE_LVL_1_BIT,

    CPUFREQ_REASON_IPC_SMART_FREQ_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_IPC_SMART_FREQ_BIT,
    CPUFREQ_REASON_UCLAMP_BIT => walt_gov_abi_ABI_CPUFREQ_REASON_UCLAMP_BIT,

);

pub(crate) const MAX_UTIL: usize = raw::MAX_UTIL as usize;
pub(crate) const SCALE: usize = raw::walt_gov_abi_WALT_GOV_SCALE as usize;

#[derive(Clone, Copy)]
pub(crate) struct Cluster(NonNull<raw::walt_sched_cluster>);

#[inline(always)]
pub(crate) fn cluster(cpu: PossibleCpu) -> Option<Cluster> {
    // SAFETY: The possible CPU selects permanent WALT rq storage. A null cluster can occur
    // before topology publication, so callers must handle a missing cluster.
    unsafe {
        let rq = cpu.offset().ptr(addr_of_mut!(raw::walt_rq));
        NonNull::new(addr_of!((*rq).cluster).read()).map(Cluster)
    }
}

impl Cluster {
    #[inline(always)]
    pub(crate) fn id(self) -> usize {
        // SAFETY: Published WALT topology is immutable through the governor lifetime.
        unsafe { addr_of!((*self.0.as_ptr()).id).read() as usize }
    }

    #[inline(always)]
    pub(crate) fn partial(self) -> bool {
        // SAFETY: The cluster mask is immutable after publication. WALT halt/resume uses
        // atomic bitops under halt_lock on the permanent partial mask. The original C
        // intersection also samples it without that lock and can observe a stale mask.
        unsafe {
            let cpus = addr_of!((*self.0.as_ptr()).cpus).cast::<usize>();
            let halted = addr_of_mut!(raw::__cpu_partial_halt_mask).cast::<usize>();
            (0..bindings::CONFIG_NR_CPUS.div_ceil(usize::BITS)).any(|word| {
                cpus.add(word as usize).read()
                    & AtomicUsize::from_ptr(halted.add(word as usize)).load(Ordering::Relaxed)
                    != 0
            })
        }
    }

    #[inline(always)]
    pub(crate) fn lrpb(self) -> bool {
        // SAFETY: The cluster and its smart-frequency state are live.
        unsafe { raw::walt_gov_in_lrpb(self.0.as_ptr()) }
    }

    #[inline(always)]
    pub(crate) fn ipc_active(self) -> bool {
        // SAFETY: WALT publishes the info object before governor start. Smart-frequency
        // initialization and configuration write the mask without the policy update lock.
        // Like the original C reader, this tolerates either old or new mask without tearing.
        unsafe {
            let info = addr_of!((*self.0.as_ptr()).smart_freq_info).read();
            !info.is_null()
                && read_once::read_u32::<0>(
                    addr_of!((*info).smart_freq_ipc_participation_mask).cast(),
                ) != 0
        }
    }

    #[inline(always)]
    pub(crate) fn update_capacities(self) {
        // SAFETY: The policy update lock covers the original smart-frequency update.
        unsafe { raw::update_smart_freq_capacities_one_cluster(self.0.as_ptr()) };
    }

    #[inline(always)]
    fn cap(self, row: usize) -> u32 {
        let id = self.id();
        if id >= CLUSTERS {
            return i32::MAX as u32;
        }
        // SAFETY: The constant row and checked column select one aligned u32. The WALT
        // smart-frequency update, the core_ctl rollover checkpoint after dropping its
        // state lock, and halt/resume under halt_lock write the respective rows. As in C,
        // these loads can race with those writers and accept a stale cap or mixed rows.
        unsafe {
            read_once::read_u32::<0>(
                addr_of!(raw::freq_cap)
                    .cast::<u32>()
                    .add(row * CLUSTERS + id)
                    .cast(),
            )
        }
    }

    #[inline(always)]
    pub(crate) fn smart_cap(self) -> u32 {
        self.cap(raw::walt_gov_abi_WALT_GOV_SMART_CAP as usize)
    }

    #[inline(always)]
    pub(crate) fn high_cap(self) -> u32 {
        self.cap(raw::walt_gov_abi_WALT_GOV_HIGH_CAP as usize)
    }

    #[inline(always)]
    pub(crate) fn partial_cap(self) -> u32 {
        self.cap(raw::walt_gov_abi_WALT_GOV_PARTIAL_CAP as usize)
    }

    #[inline(always)]
    pub(crate) fn trailblazer_floor(self) -> u32 {
        let id = self.id();
        if id >= CLUSTERS {
            return 0;
        }
        // SAFETY: The checked ID selects an aligned u32. WALT's platform configuration
        // supplies the floor at initialization. The original C reader takes no lock.
        unsafe {
            AtomicU32::from_ptr(
                addr_of_mut!(raw::trailblazer_floor_freq)
                    .cast::<u32>()
                    .add(id),
            )
            .load(Ordering::Relaxed)
        }
    }
}

macro_rules! sample {
    ($(#[$doc:meta])+ $name:ident, $typ:ty, $read:ident, $value:ident) => {
        $(#[$doc])+
        #[inline(always)]
        pub(crate) fn $name() -> $typ {
            // SAFETY: The permanent C scalar is naturally aligned at the sampled width.
            // The original C reader also samples without synchronizing with the writers
            // documented here. A non-tearing load can still observe an old value.
            unsafe { read_once::$read::<0>(addr_of!(raw::$value).cast()) as $typ }
        }
    };
}

macro_rules! sample_marked {
    ($(#[$doc:meta])+ $name:ident, $typ:ty, $atomic:ty, $value:ident) => {
        $(#[$doc])+
        #[inline(always)]
        pub(crate) fn $name() -> $typ {
            // SAFETY: The permanent scalar has the native width and alignment. Its writers
            // are serialized by initialization or use the kernel's matching marked access.
            // As with the original C read, neither freshness nor ordering is guaranteed.
            unsafe { <$atomic>::from_ptr(addr_of_mut!(raw::$value)) }.load(Ordering::Relaxed)
                as $typ
        }
    };
}

sample!(
    /// WALT rollover changes the window with the rq locks and `sched_ravg_window_lock` held.
    /// This reader also runs in the slow worker, outside those locks.
    window,
    u64,
    read_u32,
    sched_ravg_window
);

sample!(
    /// `walt_init_window_dep` updates the divisor at setup and in the locked window rollover.
    /// Governor utilization sampling does not take the window lock or pair these two loads.
    scale_divisor,
    u64,
    read_u32,
    walt_scale_demand_divisor
);

sample_marked!(
    /// `proc_douintvec_minmax` uses WRITE_ONCE without a shared scheduler lock.
    ed_boost,
    u32,
    AtomicU32,
    sysctl_ed_boost_pct
);

sample_marked!(
    /// `proc_dointvec_minmax` uses WRITE_ONCE without a shared scheduler lock.
    conservative_pl,
    u32,
    AtomicU32,
    sysctl_sched_conservative_pl
);

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
sample_marked!(
    /// `proc_dointvec_minmax` uses WRITE_ONCE without the camera callback lock.
    camera_enabled,
    u32,
    AtomicI32,
    sysctl_sched_freq_cam_cpu02_pressure_enable
);

sample!(
    /// WALT configures the feature bits at setup. `walt_features_handler` can update them
    /// under `FEATURES_LOCK`, which the scheduler reader does not take.
    features,
    u64,
    read_u32,
    sysctl_walt_features
);

sample_marked!(
    /// Platform configuration sets the SoC flags during WALT initialization.
    soc_flags,
    u64,
    AtomicUsize,
    soc_flags
);

#[inline(always)]
pub(crate) fn trailblazer_enabled() -> bool {
    features() & raw::walt_gov_abi_ABI_WALT_FEAT_TRAILBLAZER_BIT as u64 != 0
}

#[inline(always)]
pub(crate) fn thermal_enabled() -> bool {
    soc_flags() & raw::walt_gov_abi_ABI_SOC_ENABLE_THERMAL_HALT_LOW_FREQ_BIT as u64 != 0
}

#[inline(always)]
pub(crate) fn capacity(cpu: PossibleCpu) -> usize {
    // SAFETY: Each possible CPU has a permanent aligned word. Architecture topology
    // assigns it in topology_set_cpu_scale() without the governor update lock. The old
    // C arch_scale_cpu_capacity() load likewise accepts a stale value.
    unsafe { read_once::read_word::<0>(cpu.offset().ptr(addr_of_mut!(bindings::cpu_scale)).cast()) }
}

#[inline(always)]
pub(crate) fn walt_disabled() -> bool {
    // SAFETY: WALT init clears this permanent byte in stop_machine(). As in the C
    // adaptive API, this tests the flag without acquiring a lock or publishing state.
    unsafe { read_once::read_u8::<0>(addr_of!(raw::walt_disabled).cast()) != 0 }
}

pub(crate) fn set_disabled(value: bool) {
    // SAFETY: These writes occur at the CPUFreq start/stop lifecycle boundaries.
    unsafe { AtomicBool::from_ptr(addr_of_mut!(DISABLED)) }.store(value, Ordering::Relaxed);
}

pub(crate) fn now() -> u64 {
    // SAFETY: The WALT clock can be read in both scheduler and process context.
    unsafe { raw::walt_sched_clock() }
}

#[inline(always)]
pub(crate) fn ipc_freq(cpu: PossibleCpu, time: u64) -> u32 {
    // SAFETY: The CPU has an initialized WALT cluster and the caller holds the update lock.
    unsafe { raw::get_cluster_ipc_level_freq(cpu.id() as i32, time) }
}

#[inline(always)]
pub(crate) fn state_one() -> bool {
    // SAFETY: The WALT mask helper samples the permanent halt masks under the original rules.
    unsafe { raw::walt_gov_state_one() }
}

/// Whether the OEM keeps the adaptive frequency floors on a partially halted cluster.
#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
pub(crate) fn adaptive_on_partial_halt() -> bool {
    // SAFETY: The OEM hook samples one scalar setting and has no preconditions.
    unsafe { raw::walt_oem_adaptive_on_partial_halt() }
}

/// Without OEM hooks the floors are always skipped on a partially halted cluster.
#[cfg(not(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS))]
#[inline(always)]
pub(crate) fn adaptive_on_partial_halt() -> bool {
    false
}

#[inline(always)]
pub(crate) fn partly_halted(cpu: PossibleCpu) -> bool {
    // SAFETY: The possible CPU selects an aligned word in the permanent halt mask.
    // WALT halt/resume uses atomic bitops under halt_lock. Like C, this lockless sample
    // can see the value before or after a bit changes.
    let word = unsafe {
        AtomicUsize::from_ptr(
            addr_of_mut!(raw::__cpu_partial_halt_mask)
                .cast::<usize>()
                .add((cpu.id() / usize::BITS) as usize),
        )
        .load(Ordering::Relaxed)
    };
    word & 1usize.wrapping_shl(cpu.id()) != 0
}

#[inline(always)]
pub(crate) fn thermal_isolated(policy: Policy<'_>) -> bool {
    // SAFETY: The governor's callback pins the policy and its related-CPU mask.
    unsafe { raw::walt_gov_thermal(policy.as_raw()) }
}

#[inline(always)]
pub(crate) fn uclamp_used() -> bool {
    #[cfg(CONFIG_UCLAMP_TASK)]
    // SAFETY: Bindgen declares the scheduler's permanent, initially false static key.
    unsafe {
        lunar::jump_label::static_branch_likely!(
            raw::sched_uclamp_used,
            bindings::static_key_false,
            key
        )
    }
    #[cfg(not(CONFIG_UCLAMP_TASK))]
    false
}

#[derive(Clone, Copy)]
pub(crate) struct Runqueue(*mut u8);

#[inline(always)]
pub(crate) fn runqueue(cpu: PossibleCpu) -> Runqueue {
    Runqueue(cpu.offset().ptr(addr_of_mut!(raw::runqueues)).cast())
}

impl Runqueue {
    #[cfg(CONFIG_UCLAMP_TASK)]
    #[inline(always)]
    fn clamp(self, offset: raw::walt_gov_abi) -> usize {
        // SAFETY: The generated offset names one aligned u32 in a permanent rq. The core
        // sets it with WRITE_ONCE under that rq's lock. As with C uclamp_rq_get(), this
        // uses READ_ONCE semantics without taking the remote rq lock.
        unsafe { AtomicU32::from_ptr(self.0.add(offset as usize).cast()) }.load(Ordering::Relaxed)
            as usize
    }

    #[inline(always)]
    pub(crate) fn uclamp_min(self) -> usize {
        #[cfg(CONFIG_UCLAMP_TASK)]
        return self.clamp(raw::walt_gov_abi_WALT_GOV_RQ_UCLAMP_MIN);
        #[cfg(not(CONFIG_UCLAMP_TASK))]
        0
    }

    #[inline(always)]
    pub(crate) fn uclamp_max(self) -> usize {
        #[cfg(CONFIG_UCLAMP_TASK)]
        return self.clamp(raw::walt_gov_abi_WALT_GOV_RQ_UCLAMP_MAX);
        #[cfg(not(CONFIG_UCLAMP_TASK))]
        SCALE
    }
}

#[inline(always)]
pub(crate) fn clamped_freq(cpu: PossibleCpu) -> bool {
    // SAFETY: The permanent WALT rq contains two aligned unsigned longs. WALT enqueue and
    // dequeue update them under that CPU's rq lock. The original C reader does not lock
    // a sibling rq. Each load is non-tearing and may see an old value or one half of an update.
    unsafe {
        let rq = cpu.offset().ptr(addr_of_mut!(raw::walt_rq));
        let limits = addr_of!((*rq).uclamp_limit).cast();
        read_once::read_word::<0>(limits) != 0
            || read_once::read_word::<{ size_of::<usize>() }>(limits) != SCALE
    }
}

pub(crate) fn default_rtg(cpu: u32) -> u32 {
    // SAFETY: CPUFreq supplies a possible representative CPU with initialized WALT topology.
    unsafe {
        if raw::walt_gov_first_cluster(cpu as i32) {
            1_000_000
        } else if raw::walt_gov_last_cluster(cpu as i32) {
            0
        } else {
            768_000
        }
    }
}

pub(crate) fn rerun(cpu: u32) {
    // SAFETY: The representative CPU is valid. The helper takes its rq lock with IRQ save.
    unsafe { raw::walt_gov_rerun(cpu as i32) };
}

pub(crate) fn count_limits(_policy: Policy<'_>) {
    #[cfg(CONFIG_SCHED_WALT_STATS)]
    // SAFETY: This governor lifecycle callback pins the policy across the stats operation.
    unsafe {
        raw::walt_gov_count_limits(_policy.as_raw())
    };
}

#[cold]
pub(crate) fn dump_backwards(state: State<'_>, current: u64, last: u64) {
    let _rcu = rcu::read_lock();
    // SAFETY: CPU hotplug updates the online mask with atomic bitops. As in C, this
    // diagnostic takes a possibly stale mask sample without the hotplug lock. RCU pins
    // attached states reached from CPU slots and the diagnostic skips a NULL policy.
    unsafe {
        raw::walt_gov_dump_header();
        for cpu in super::super::possible_cpus() {
            let words = addr_of_mut!(bindings::__cpu_online_mask).cast::<usize>();
            if AtomicUsize::from_ptr(words.add(cpu.id() as usize / usize::BITS as usize))
                .load(Ordering::Relaxed)
                & 1usize.wrapping_shl(cpu.id())
                == 0
            {
                continue;
            }
            let slot = cpu_slot(cpu);
            let policy_ws = slot
                .load_policy()
                .map_or(0, |raw| State(raw, PhantomData).last_ws());
            raw::walt_gov_dump_cpu(slot.id() as i32, slot.ws(), policy_ws);
        }
        let related = state.policy().related_mask().cast::<usize>().read();
        raw::walt_gov_dump_end(related, current, last);
    }
}

#[inline(always)]
pub(crate) fn trace_util(state: State<'_>, cpu: Cpu, flags: u32) {
    // SAFETY: The original trace event copies scalar samples synchronously under the update lock.
    unsafe {
        if trace_enabled!(__tracepoint_waltgov_util_update) {
            raw::rust_do_trace_waltgov_util_update(
                cpu.id() as i32,
                cpu.util(),
                state.avg_cap(),
                capacity(cpu.cpu()),
                cpu.nl(),
                cpu.pl(),
                u32::from(cpu.rtg_active()),
                flags,
                state.tunables().boost(),
                state.tunables().pl(),
            );
        }
    }
}

#[inline(always)]
pub(crate) fn trace_next(
    state: State<'_>,
    util: usize,
    max: usize,
    raw_freq: u32,
    freq: u32,
    driver: Cpu,
    final_freq: u32,
) {
    // SAFETY: The policy is live and the tracepoint does not retain any borrowed argument.
    unsafe {
        if trace_enabled!(__tracepoint_waltgov_next_freq) {
            raw::rust_do_trace_waltgov_next_freq(
                state.policy().as_raw(),
                util,
                max,
                raw_freq,
                freq,
                state.cached(),
                state.needs_update(),
                state.thermal(),
                driver.id(),
                driver.reasons(),
                state.ipc_freq(),
                final_freq,
            );
        }
    }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
fn oem_trace_enabled(key: *const i32) -> bool {
    if key.is_null() {
        return false;
    }
    // SAFETY: The descriptor refers to the permanent atomic counter of the trace key.
    // A relaxed read of the raw counter admits only positive counts. The C
    // tracepoint still performs the jump-label and RCU checks.
    unsafe { AtomicI32::from_ptr(key.cast_mut()).load(Ordering::Relaxed) > 0 }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
pub(crate) fn fuse_floor(freq: &mut u32, cluster: Cluster, cpu: Cpu, driver: Cpu) {
    if cfg!(CONFIG_LOCKDEP)
        || oem_governor().is_some_and(|hooks| oem_trace_enabled(hooks.floor_key))
    {
        trace_fuse_floor(freq, cluster, cpu, driver);
    }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[cold]
#[inline(never)]
fn trace_fuse_floor(freq: &mut u32, cluster: Cluster, cpu: Cpu, driver: Cpu) {
    let old_reasons = driver.reasons();
    let mut reasons = old_reasons;
    // SAFETY: The synchronous tracepoint can edit the local frequency and reason sample.
    unsafe {
        raw::walt_oem_trace_floor_frequency(freq, cluster.id() as i32, cpu.id(), &mut reasons);
    }
    if reasons != old_reasons {
        driver.set_reasons(reasons);
    }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
pub(crate) fn kt_boost(index: PossibleCpu, cpu: Cpu, util: &mut usize) {
    if cfg!(CONFIG_LOCKDEP) || oem_governor().is_some_and(|hooks| oem_trace_enabled(hooks.load_key))
    {
        *util = trace_kt_boost(index, cpu, *util);
    }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[cold]
#[inline(never)]
fn trace_kt_boost(index: PossibleCpu, cpu: Cpu, util: usize) -> usize {
    let mut sampled_util: lunar::ffi::c_ulong = util;
    let old_flags = cpu.flags();
    let old_reasons = cpu.reasons();
    let mut flags = old_flags;
    let mut reasons = old_reasons;
    // SAFETY: The tracepoint edits private scalar samples and cannot retain their addresses.
    unsafe {
        raw::walt_oem_trace_boost_cpu_load(index.id(), &mut sampled_util, &mut flags, &mut reasons);
    }
    if flags != old_flags {
        cpu.set_flags(flags);
    }
    if reasons != old_reasons {
        cpu.set_reasons(reasons);
    }
    sampled_util
}

#[inline(always)]
pub(crate) fn platform_freq(
    state: State<'_>,
    util: usize,
    max: usize,
    freq: u32,
    low: u32,
    high: u32,
    reasons: u32,
) -> u32 {
    let mut next = freq as lunar::ffi::c_ulong;
    // SAFETY: The synchronous callback's mutable update flag is governed by the update lock.
    unsafe {
        raw::walt_gov_platform(
            util,
            state.policy().hardware_max() as usize,
            max,
            &mut next,
            state.policy().as_raw(),
            addr_of_mut!((*state.0.as_ptr()).need_freq_update),
            low,
            high,
            reasons,
        );
    }
    next as u32
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
pub(crate) fn camera_freq(state: State<'_>, util: usize, freq: u32) -> u32 {
    let Some(hooks) = oem_governor() else {
        return freq;
    };
    // SAFETY: On arm64 the function pointer slot is pointer-sized and aligned. A single
    // relaxed load matches the original READ_ONCE and pairs with the provider's WRITE_ONCE.
    let callback = unsafe {
        AtomicPtr::<lunar::ffi::c_void>::from_ptr(hooks.adjust_callback_slot.cast_mut().cast())
            .load(Ordering::Relaxed)
    };
    if callback.is_null() {
        return freq;
    }
    // SAFETY: The C hook receives the exact snapshot and invokes it with its original ABI
    // and lifetime contract. The policy update lock protects the mutable flag for the call.
    unsafe {
        raw::walt_oem_adjust_frequency(
            callback,
            util,
            state.driving(),
            freq,
            state.policy().as_raw(),
            addr_of_mut!((*state.0.as_ptr()).need_freq_update),
        )
    }
}

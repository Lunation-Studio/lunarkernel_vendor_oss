// SPDX-License-Identifier: GPL-2.0-only

//! Typed samples of permanent C scheduler state and WALT's pause API.
#![allow(unsafe_code)]

use super::{
    b,
    c,
    CLUSTERS,
    CPUS, //
};
use crate::core_ctl::Mask;
use core::{
    mem::{
        offset_of,
        size_of, //
    },
    ptr::{
        addr_of,
        addr_of_mut, //
    },
    sync::atomic::{
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use lunar::{
    cpu::PossibleCpu,
    sync::read_once, //
};

#[no_mangle]
static cpus_paused_by_us: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static cpus_part_paused_by_us: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static mut cpus_for_sbt_pause: b::cpumask = b::cpumask { bits: [0] };

#[no_mangle]
static part_haltable_cpus: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
static now_is_sbt: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[no_mangle]
static prev_is_sbt: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

const _: () = {
    assert!(size_of::<b::cpumask>() == size_of::<Mask>());
    assert!(offset_of!(b::cpumask, bits) == 0);
    assert!(size_of::<c::sched_avg_stats>() == 5 * size_of::<i32>());
};

pub(crate) const fn all_mask() -> Mask {
    Mask(u64::MAX >> (u64::BITS - b::CONFIG_NR_CPUS))
}

pub(crate) fn default_mask() -> Mask {
    Mask(u64::MAX.wrapping_shr(u64::BITS.wrapping_sub(cpu_limit())))
}

#[inline(always)]
pub(crate) fn mask_weight(mask: Mask) -> u32 {
    let bits = mask.0 & all_mask().0;
    if b::CONFIG_NR_CPUS <= u32::BITS {
        (bits as u32).count_ones()
    } else {
        bits.count_ones()
    }
}

/// Samples a C mask without creating a shared reference to its mutable storage.
///
/// # Safety
/// The pointer must name a live, aligned `cpumask`. Writers use native-width accesses.
#[inline(always)]
unsafe fn mask_at(mask: *const b::cpumask) -> Mask {
    // SAFETY: Each WALT cpumask is one word, and the caller supplies its writer protocol.
    Mask(unsafe { read_once::read_u64::<0>(mask.cast()) })
}

#[inline(always)]
pub(crate) fn has_cpu(mask: Mask) -> bool {
    mask.0.trailing_zeros() < cpu_limit()
}

#[inline(always)]
fn cpu_limit() -> u32 {
    // SAFETY: Boot CPU setup fixes nr_cpu_ids before WALT is initialized.
    unsafe { addr_of!(b::nr_cpu_ids).read() }
}

#[inline(always)]
pub(crate) fn possible() -> Mask {
    // SAFETY: The possible mask is permanent and fixed after boot CPU setup.
    Mask(unsafe { addr_of!(b::__cpu_possible_mask).read().bits[0] as u64 })
}

#[inline(always)]
pub(crate) fn online() -> Mask {
    // SAFETY: CPU hotplug changes bits in the permanent online mask with atomic bitops.
    unsafe { mask_at(addr_of!(b::__cpu_online_mask)) }
}

#[inline(always)]
pub(crate) fn halted() -> Mask {
    // SAFETY: walt_halt.c changes bits in this mask using bitops under halt_lock.
    unsafe { mask_at(addr_of!(c::__cpu_halt_mask)) }
}

#[inline(always)]
pub(crate) fn part_halted() -> Mask {
    // SAFETY: walt_halt.c changes bits in this mask using bitops under halt_lock.
    unsafe { mask_at(addr_of!(c::__cpu_partial_halt_mask)) }
}

pub(crate) fn is_active(cpu: u32) -> bool {
    // SAFETY: CPU hotplug changes bits in the permanent active mask with atomic bitops.
    let active = unsafe { mask_at(addr_of!(b::__cpu_active_mask)) };
    active.has(cpu) && !halted().has(cpu) && !part_halted().has(cpu)
}

#[inline(always)]
fn claim_slot(partial: bool) -> &'static AtomicU64 {
    if partial {
        &cpus_part_paused_by_us
    } else {
        &cpus_paused_by_us
    }
}

#[inline(always)]
pub(crate) fn claimed(partial: bool) -> Mask {
    Mask(claim_slot(partial).load(Relaxed))
}

pub(crate) fn record_claims(cpus: Mask, pause: bool, partial: bool) {
    // The window path and the core control thread both update the claims after their
    // halt calls return, without a common lock. A single atomic read-modify-write keeps
    // one path from writing back a stale mask over the other's bits.
    let slot = claim_slot(partial);
    if pause {
        slot.fetch_or(cpus.0, Relaxed);
    } else {
        slot.fetch_and(!cpus.0, Relaxed);
    }
}

pub(crate) fn set_haltable(cpus: Mask, enabled: bool) {
    // Writers for different clusters can run at the same time; each changes only its own
    // cluster's bits with one atomic operation.
    if enabled {
        part_haltable_cpus.fetch_or(cpus.0, Relaxed);
    } else {
        part_haltable_cpus.fetch_and(!cpus.0, Relaxed);
    }
}

#[inline(always)]
pub(crate) fn quiet() -> bool {
    // SAFETY: The power-transition and WALT initialization paths publish this C bool.
    unsafe { read_once::read_u8::<0>(addr_of!(c::walt_quiet_state).cast()) != 0 }
}

pub(crate) fn disabled() -> bool {
    // SAFETY: WALT's stop_machine initialization path clears this C bool.
    unsafe { read_once::read_u8::<0>(addr_of!(c::walt_disabled).cast()) != 0 }
}

#[inline(always)]
pub(crate) fn rotation_stop() -> u64 {
    // SAFETY: The WALT rotation update path writes this aligned timestamp as a u64 outside
    // state_lock; preserve the original unlocked sampling of rotation hysteresis.
    unsafe { read_once::read_u64::<0>(addr_of!(c::walt_rotation_stop_hyst_start_ts).cast()) }
}

#[inline(always)]
pub(crate) fn clock() -> u64 {
    // SAFETY: WALT's scheduler clock is callable from the scheduler and process contexts.
    unsafe { c::walt_sched_clock() }
}

#[inline(always)]
pub(crate) fn now_ms() -> i64 {
    // SAFETY: ktime_get is non-sleeping and needs no caller-owned storage.
    unsafe { b::ktime_get() / 1_000_000 }
}

#[inline(always)]
pub(crate) fn util_pct(cpu: u32) -> u32 {
    // SAFETY: The rollover iterator supplies initialized possible CPUs.
    unsafe { c::sched_get_cpu_util_pct(cpu as i32) }
}

#[inline(always)]
fn wrq(cpu: u32) -> *const c::walt_rq {
    // SAFETY: Callers use CPUs from the initialized topology or from configured cluster LRUs.
    unsafe { PossibleCpu::new_unchecked(cpu) }
        .offset()
        .ptr(addr_of_mut!(c::walt_rq))
}

#[inline(always)]
pub(crate) fn high_irqload(cpu: u32) -> bool {
    // SAFETY: walt.c updates high_irqload under the CPU's rq lock and enforces IRQ load
    // through its own mask lock. Core control takes neither writer lock and samples each once.
    unsafe {
        read_once::read_u8::<{ offset_of!(c::walt_rq, high_irqload) }>(wrq(cpu).cast()) != 0
            || mask_at(addr_of!(c::walt_enforce_high_irq_cpu_mask)).has(cpu)
    }
}

#[inline(always)]
pub(crate) fn sched_clusters() -> usize {
    // SAFETY: WALT publishes the cluster count with topology before core_ctl_init.
    unsafe { addr_of!(c::num_sched_clusters).read() as usize }
}

#[inline(always)]
fn ordered_mask(index: usize) -> Mask {
    // SAFETY: WALT builds cpu_array[0] and publishes the fixed topology before core_ctl_init.
    unsafe { Mask((*addr_of!(c::cpu_array).read().read().add(index)).bits[0] as u64) }
}

#[inline(always)]
pub(crate) fn non_large_mask(count: usize) -> Mask {
    let mut cpus = 0;
    for index in 0..count.saturating_sub(1).min(CLUSTERS - 1) {
        cpus |= ordered_mask(index).0;
    }
    Mask(cpus)
}

#[inline(always)]
pub(crate) fn large_busy() -> bool {
    let last = sched_clusters().wrapping_sub(1);
    if last >= CLUSTERS {
        return false;
    }
    let mask = ordered_mask(last);
    let mut cpus = mask;
    let Some(first) = cpus.next() else {
        return false;
    };
    // SAFETY: The cluster's CPUs have permanent rq storage. WALT capacity updates write
    // cpu_capacity_orig under the rq lock; SBT samples it without acquiring that lock.
    let capacity = |cpu| unsafe {
        read_once::read_word::<{ offset_of!(c::walt_rq, cpu_capacity_orig) }>(wrq(cpu).cast())
    };
    // SAFETY: WALT updates cumulative_runnable_avg_scaled under the CPU rq lock.
    let util = |cpu| unsafe {
        read_once::read_u64::<
            {
                offset_of!(c::walt_rq, walt_stats)
                    + offset_of!(c::walt_sched_stats, cumulative_runnable_avg_scaled)
            },
        >(wrq(cpu).cast())
        .min(capacity(cpu) as u64)
    };
    mask.into_iter().any(|cpu| util(cpu) > 200) && capacity(first) >= 700
}

pub(crate) fn topology() -> impl Iterator<Item = Mask> {
    // SAFETY: The one-shot core_ctl init runs after WALT publishes its cluster list, whose
    // nodes and CPU memberships remain resident. Walk in list order as in the C initializer.
    let head = addr_of!(c::cluster_head);
    // SAFETY: The initialized list sentinel and node pointers have permanent storage.
    let mut node = unsafe { (*head).next };
    core::iter::from_fn(move || {
        if core::ptr::eq(node, head) || node.is_null() {
            return None;
        }
        // SAFETY: This is a list member of a permanent walt_sched_cluster.
        unsafe {
            let cluster = node
                .cast::<u8>()
                .sub(offset_of!(c::walt_sched_cluster, list))
                .cast::<c::walt_sched_cluster>();
            node = (*node).next;
            Some(Mask((*cluster).cpus.bits[0] as u64))
        }
    })
}

pub(crate) fn cpu_device(cpu: u32) -> Option<bool> {
    // SAFETY: CPU devices with WALT topology membership stay registered through core_ctl init.
    let disabled = unsafe { c::walt_core_ctl_cpu_disabled(cpu) };
    (disabled >= 0).then_some(disabled > 0)
}

#[derive(Clone, Copy)]
pub(crate) enum Metric {
    Running,
    Misfit,
    Max,
    Scaled,
    Giant,
}

#[derive(Clone, Copy)]
pub(crate) struct Stats(*const c::sched_avg_stats);

#[derive(Clone, Copy)]
pub(crate) struct CpuStats(*const c::sched_avg_stats);

impl Stats {
    #[inline(always)]
    pub(crate) fn cpus(self, mask: Mask) -> impl Iterator<Item = (u32, CpuStats)> {
        Mask(mask.0 & ((1u64 << CPUS) - 1)).map(move |cpu| {
            // SAFETY: The mask yields indices strictly below the fixed table length.
            (cpu, CpuStats(unsafe { self.0.add(cpu as usize) }))
        })
    }
}

impl CpuStats {
    #[inline(always)]
    pub(crate) fn read(self, metric: Metric) -> i32 {
        // SAFETY: sched_avg returns a permanent WALT_NR_CPUS table. Its poll path writes each
        // integer in the per-CPU rq sampling loop. Rollover normally serializes the snapshot.
        unsafe {
            let ptr = self.0.cast();
            let value = match metric {
                Metric::Running => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr) }>(ptr)
                }
                Metric::Misfit => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_misfit) }>(ptr)
                }
                Metric::Max => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_max) }>(ptr)
                }
                Metric::Scaled => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_scaled) }>(ptr)
                }
                Metric::Giant => {
                    read_once::read_u32::<{ offset_of!(c::sched_avg_stats, nr_giant) }>(ptr)
                }
            };
            value as i32
        }
    }
}

#[inline(always)]
pub(crate) fn poll_stats() -> Stats {
    static EMPTY: [c::sched_avg_stats; CPUS] = [c::sched_avg_stats {
        nr: 0,
        nr_misfit: 0,
        nr_max: 0,
        nr_scaled: 0,
        nr_giant: 0,
    }; CPUS];
    // SAFETY: sched_avg publishes its permanent result table after polling initialized CPUs.
    let stats = unsafe { c::sched_get_nr_running_avg() };
    Stats(if stats.is_null() {
        EMPTY.as_ptr()
    } else {
        stats
    })
}

#[inline(always)]
pub(crate) fn update_smart_freq(window: u64, giant: i32, big: i32, wakeups: u32) {
    // SAFETY: The window path has dropped state_lock and keeps the original lock order.
    unsafe {
        c::walt_rotation_checkpoint(window, giant);
        c::smart_freq_update_reason_common(window, big, wakeups);
    }
}

#[inline(always)]
pub(crate) fn sbt_enabled() -> bool {
    // SAFETY: The proc_douintvec_minmax handler writes this u32 with WRITE_ONCE.
    unsafe { read_once::read_u32::<0>(addr_of!(c::sysctl_sched_sbt_enable).cast()) != 0 }
}

#[inline(always)]
pub(crate) fn sbt_delay() -> i32 {
    // SAFETY: The proc_douintvec handler writes this u32; the SBT counter is an int.
    unsafe { read_once::read_u32::<0>(addr_of!(c::sysctl_sched_sbt_delay_windows).cast()) as i32 }
}

#[inline(always)]
pub(crate) fn sbt_mask() -> Mask {
    // SAFETY: walt_proc_sbt_pause_handler copies the permanent mask under SBT_PAUSE_LOCK.
    // The rollover reader does not take that mutex and tolerates either complete word.
    unsafe { mask_at(addr_of!(cpus_for_sbt_pause)) }
}

#[inline(always)]
pub(crate) fn sbt_flag(current: bool) -> bool {
    if current {
        now_is_sbt.load(Relaxed)
    } else {
        prev_is_sbt.load(Relaxed)
    }
}

#[inline(always)]
pub(crate) fn set_sbt_flag(current: bool, value: bool) {
    if current {
        now_is_sbt.store(value, Relaxed)
    } else {
        prev_is_sbt.store(value, Relaxed)
    }
}

#[inline(always)]
pub(crate) fn halt_sbt(mask: &mut Mask, pause: bool) {
    let mut cpus = b::cpumask {
        bits: [mask.0 as _],
    };
    // SAFETY: The mutable mask lives through the synchronous halt API, without state_lock.
    unsafe {
        if pause {
            c::walt_pause_cpus(&mut cpus, c::pause_client_PAUSE_SBT);
        } else {
            c::walt_resume_cpus(&mut cpus, c::pause_client_PAUSE_SBT);
        }
    }
    *mask = Mask(cpus.bits[0] as u64);
}

pub(crate) fn halt_core_ctl(mask: &mut Mask, pause: bool, partial: bool) -> i32 {
    let mut cpus = b::cpumask {
        bits: [mask.0 as _],
    };
    let client = c::pause_client_PAUSE_CORE_CTL;
    // SAFETY: walt_halt borrows and may narrow the local mask, and takes its own locks after
    // state_lock was dropped in the selection pass.
    let ret = unsafe {
        match (pause, partial) {
            (true, true) => c::walt_partial_pause_cpus(&mut cpus, client),
            (true, false) => c::walt_pause_cpus(&mut cpus, client),
            (false, true) => c::walt_partial_resume_cpus(&mut cpus, client),
            (false, false) => c::walt_resume_cpus(&mut cpus, client),
        }
    };
    *mask = Mask(cpus.bits[0] as u64);
    ret
}

pub(crate) fn log_group(cpu: u32) {
    // SAFETY: This fixed format takes an int.
    unsafe {
        b::_printk(
            c"\x016core_ctl: Creating CPU group %d\n".as_ptr().cast(),
            cpu as i32,
        )
    };
}

pub(crate) fn log_cluster_limit() {
    // SAFETY: This fixed format takes an unsigned int.
    unsafe {
        b::_printk(
            c"\x013core_ctl: Unsupported number of clusters. Only %u supported\n"
                .as_ptr()
                .cast(),
            CLUSTERS as u32,
        )
    };
}

pub(crate) fn log_cpu_limit() {
    // SAFETY: This fixed format takes no arguments.
    unsafe {
        b::_printk(
            c"\x013core_ctl: HW configuration not supported\n"
                .as_ptr()
                .cast(),
        )
    };
}

pub(crate) fn log_cpu_init(cpu: u32) {
    // SAFETY: This fixed format takes an unsigned int.
    unsafe { b::_printk(c"\x016core_ctl: Init CPU%u state\n".as_ptr().cast(), cpu) };
}

pub(crate) fn log_group_error(error: i32) {
    // SAFETY: This fixed format takes an int.
    unsafe {
        b::_printk(
            c"\x014core_ctl: unable to create core ctl group: %d\n"
                .as_ptr()
                .cast(),
            error,
        )
    };
}

#[inline(always)]
pub(crate) fn log_select(cpu: u32, pause: bool) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: This call passes only scalar arguments to the original pr_debug formats.
    unsafe {
        c::walt_core_ctl_debug_select(cpu, pause)
    };
    let _ = (cpu, pause);
}

#[inline(always)]
pub(crate) fn log_adjust(cpu: u32, active: u32, need: u32) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: This call passes only scalar arguments to the original pr_debug format.
    unsafe {
        c::walt_core_ctl_debug_adjust(cpu, active, need)
    };
    let _ = (cpu, active, need);
}

#[inline(always)]
pub(crate) fn log_halt_error(cpus: Mask, claims: Mask, pause: bool, partial: bool) {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: The logger formats the two local masks synchronously.
    unsafe {
        let cpus = b::cpumask {
            bits: [cpus.0 as _],
        };
        let claims = b::cpumask {
            bits: [claims.0 as _],
        };
        c::walt_core_ctl_debug_halt(&cpus, &claims, pause, partial);
    }
    let _ = (cpus, claims, pause, partial);
}

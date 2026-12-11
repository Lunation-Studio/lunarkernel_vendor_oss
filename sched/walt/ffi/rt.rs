// SPDX-License-Identifier: GPL-2.0-only

//! WALT's per-CPU and per-task reads for RT placement, the C entry points of RT placement, the
//! RT task arrival times that walt.c also writes, and the C helpers they call.

use core::{
    ptr::{
        addr_of,
        addr_of_mut, //
    },
    sync::atomic::{
        AtomicU32,
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use lunar::{
    bindings::{
        cpumask as raw_cpumask,
        ctl_table,
        task_struct, //
    },
    cpu::{
        PerCpuOffset,
        PerCpuValue,
        PossibleCpu, //
    },
    cpumask::{
        self,
        CpuId,
        Cpumask,
        Static, //
    },
    error::Error,
    ffi::{
        c_int,
        c_void, //
    },
    sched::Rq,
    sync::rcu,
    sysctl::{
        Parser,
        Request, //
    },
    task::Task,
    vendor_hook::register_restricted as register, //
};

use super::generated as c;
use crate::rt::{
    find_lowest_rq,
    select_task_rq_rt, //
};

/// C `SD_BALANCE_WAKE`.
pub(crate) const SD_BALANCE_WAKE: c_int = c::walt_rt_abi_WALT_RT_SD_BALANCE_WAKE as c_int;

/// C `SD_BALANCE_FORK`.
pub(crate) const SD_BALANCE_FORK: c_int = c::walt_rt_abi_WALT_RT_SD_BALANCE_FORK as c_int;

/// C `WF_SYNC`.
pub(crate) const WF_SYNC: c_int = c::walt_rt_abi_WALT_RT_WF_SYNC as c_int;

/// C `WALT_NR_CPUS`, where the packing search stops.
pub(crate) const WALT_NR_CPUS: c_int = c::WALT_NR_CPUS as c_int;

/// C `MSEC_TO_NSEC`, an `int`.
pub(crate) const MSEC_TO_NSEC: u32 = c::walt_rt_abi_WALT_RT_MSEC_TO_NSEC;

const SCHED_FIFO: u32 = c::walt_rt_abi_WALT_RT_SCHED_FIFO;
const SILVER_RT_SPREAD: usize = c::walt_rt_abi_WALT_RT_SILVER_RT_SPREAD as usize;
const LOW_LATENCY_MASK: u8 = c::walt_rt_abi_WALT_RT_LOW_LATENCY_MASK as u8;
const FULL_THROTTLE_BOOST: u32 = c::walt_rt_abi_WALT_RT_FULL_THROTTLE_BOOST;
const BOOST_ON_BIG: i32 = c::walt_rt_abi_WALT_RT_BOOST_ON_BIG as i32;
const TASK_SIZE: usize = c::walt_rt_abi_WALT_RT_TASK_SIZE as usize;
const NR_CPUS: u32 = lunar::bindings::CONFIG_NR_CPUS;
const WORD_BITS: u32 = usize::BITS;
const WORDS: u32 = NR_CPUS.div_ceil(WORD_BITS);

// Offsets of the fields that the loops over CPUs read, from Clang (ffi/rt.h).
const RQ_CURR: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_CURR as usize;
const RQ_STOP: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_STOP as usize;
const RQ_CLOCK_TASK: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_CLOCK_TASK as usize;
const RQ_RT_NR_RUNNING: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_NR_RUNNING as usize;
const RQ_RT_PRIO_CURR: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_PRIO_CURR as usize;
const RQ_RT_PRIO_NEXT: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_PRIO_NEXT as usize;
const RQ_UTIL_AVG: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_UTIL_AVG as usize;

#[cfg(CONFIG_CPU_IDLE)]
const RQ_IDLE_STATE: usize = c::walt_rt_layout_LUNAR_WALT_RT_RQ_IDLE_STATE as usize;

#[cfg(CONFIG_CPU_IDLE)]
const IDLE_EXIT_LATENCY: usize = c::walt_rt_layout_LUNAR_WALT_RT_IDLE_EXIT_LATENCY as usize;

const TASK_PRIO: usize = c::walt_rt_layout_LUNAR_WALT_RT_TASK_PRIO as usize;
const TASK_POLICY: usize = c::walt_rt_layout_LUNAR_WALT_RT_TASK_POLICY as usize;

// The type that each read uses has the size of the C field.
const _: () = {
    use core::mem::size_of;

    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_CURR_SIZE as usize == size_of::<usize>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_STOP_SIZE as usize == size_of::<usize>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_CLOCK_TASK_SIZE as usize == size_of::<u64>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_NR_RUNNING_SIZE as usize == size_of::<u32>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_PRIO_CURR_SIZE as usize == size_of::<i32>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_RT_PRIO_NEXT_SIZE as usize == size_of::<i32>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_UTIL_AVG_SIZE as usize == size_of::<usize>());
    #[cfg(CONFIG_CPU_IDLE)]
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_RQ_IDLE_STATE_SIZE as usize == size_of::<usize>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_IDLE_EXIT_LATENCY_SIZE as usize == size_of::<u32>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_TASK_PRIO_SIZE as usize == size_of::<i32>());
    assert!(c::walt_rt_layout_LUNAR_WALT_RT_TASK_POLICY_SIZE as usize == size_of::<u32>());
};

/// A possible CPU, with the WALT and runqueue state that RT placement reads of it.
#[derive(Clone, Copy)]
pub(crate) struct Cpu {
    cpu: PossibleCpu,
    offset: PerCpuOffset,
}

impl Cpu {
    #[inline(always)]
    pub(crate) fn of(cpu: PossibleCpu) -> Self {
        Self {
            cpu,
            offset: cpu.offset(),
        }
    }

    /// # Safety
    /// `id` is a possible CPU.
    #[inline(always)]
    unsafe fn from_id(id: u32) -> Self {
        // SAFETY: As the caller guarantees.
        Self::of(unsafe { PossibleCpu::new_unchecked(id) })
    }

    /// The CPU this code runs on (C `raw_smp_processor_id()`).
    #[inline(always)]
    pub(crate) fn this() -> Self {
        // SAFETY: The CPU that runs this is possible.
        unsafe { Self::from_id(CpuId::current().as_u32()) }
    }

    /// `cpu` if it is active (C `cpu_active(cpu)`); an active CPU is possible.
    #[inline(always)]
    pub(crate) fn active(cpu: i32) -> Option<Self> {
        if !test(cpumask::active(), cpu as u32) {
            return None;
        }
        // SAFETY: An active CPU is possible.
        Some(unsafe { Self::from_id(cpu as u32) })
    }

    /// C `cpu_active(cpu)`.
    #[inline(always)]
    pub(crate) fn is_active(self) -> bool {
        test(cpumask::active(), self.cpu.id())
    }

    #[inline(always)]
    pub(crate) fn id(self) -> i32 {
        self.cpu.id() as i32
    }

    #[inline(always)]
    fn wrq(self) -> *mut c::walt_rq {
        self.offset.ptr(addr_of_mut!(c::walt_rq))
    }

    /// The runqueue field of type `T` at `offset`, read as C reads it without the lock.
    ///
    /// # Safety
    /// `offset` is the offset of a `T` field in `struct rq` that Clang located (ffi/rt.h).
    #[inline(always)]
    unsafe fn rq_field<T>(self, offset: usize) -> T {
        let rq = self.offset.ptr(addr_of_mut!(c::runqueues)).cast::<u8>();
        // SAFETY: A possible CPU's runqueue is permanent; the caller names a field of it.
        unsafe { rq.add(offset).cast::<T>().read_volatile() }
    }

    /// C `cpu_halted(cpu)`.
    #[inline(always)]
    pub(crate) fn halted(self) -> bool {
        halted(self.id())
    }

    /// C `sched_cpu_high_irqload(cpu)`.
    #[inline(always)]
    pub(crate) fn high_irqload(self) -> bool {
        // SAFETY: The CPU's WALT runqueue is permanent; the flag is read as C reads it.
        let high = unsafe { addr_of!((*self.wrq()).high_irqload).read_volatile() };
        // SAFETY: The C mask is permanent; `Cpumask` is opaque, so racing writers are allowed.
        let enforced = unsafe { Cpumask::as_ref(addr_of!(c::walt_enforce_high_irq_cpu_mask)) };
        high || test(enforced, self.cpu.id())
    }

    /// C `capacity_orig_of(cpu)`.
    #[inline(always)]
    fn capacity_orig(self) -> usize {
        // SAFETY: The CPU's WALT runqueue is permanent; the scalar is read as C reads it.
        unsafe { addr_of!((*self.wrq()).cpu_capacity_orig).read_volatile() as usize }
    }

    /// C `cpu_util(cpu)`.
    #[inline(always)]
    pub(crate) fn util(self) -> usize {
        // SAFETY: The CPU's WALT runqueue is permanent; the scalar is read as C reads it.
        let scaled = unsafe {
            addr_of!((*self.wrq()).walt_stats.cumulative_runnable_avg_scaled).read_volatile()
        };
        scaled.min(self.capacity_orig() as u64) as usize
    }

    /// C `__cpu_overutilized(cpu, delta)`, with `unsigned long` arithmetic as C.
    #[inline(always)]
    pub(crate) fn overutilized(self, delta: c_int) -> bool {
        // SAFETY: WALT publishes every possible CPU's cluster before it registers the hooks;
        // a cluster id is below MAX_CLUSTERS, the row length of sched_capacity_margin_up.
        let margin = unsafe {
            let cluster = addr_of!((*self.wrq()).cluster).read_volatile();
            let id = addr_of!((*cluster).id).read_volatile();
            addr_of!(c::sched_capacity_margin_up)
                .cast::<u32>()
                .add(id as usize)
                .read_volatile()
        };
        self.capacity_orig().wrapping_mul(1024)
            < self
                .util()
                .wrapping_add(delta as isize as usize)
                .wrapping_mul(margin as usize)
    }

    /// C `cpu_util_cum(cpu)`.
    #[inline(always)]
    pub(crate) fn util_cum(self) -> usize {
        // SAFETY: READ_ONCE of the unsigned long that Clang located.
        unsafe { self.rq_field(RQ_UTIL_AVG) }
    }

    /// C `walt_nr_rtg_high_prio(cpu)`.
    #[inline(always)]
    pub(crate) fn nr_rtg_high_prio(self) -> u32 {
        // SAFETY: The CPU's WALT runqueue is permanent; the scalar is read as C reads it.
        unsafe { addr_of!((*self.wrq()).walt_stats.nr_rtg_high_prio_tasks).read_volatile() }
    }

    /// C `cpu_rq(cpu)->curr`, a plain read under RCU.
    #[inline(always)]
    fn curr(self, _rcu: &rcu::Guard) -> *mut task_struct {
        // SAFETY: Clang located the pointer.
        unsafe { self.rq_field(RQ_CURR) }
    }

    /// C `walt_low_latency_task(cpu_rq(cpu)->curr)`.
    #[inline(always)]
    pub(crate) fn curr_low_latency(self, rcu: &rcu::Guard) -> bool {
        // SAFETY: A task stays allocated for an RCU grace period after it stops being any
        // runqueue's curr, and the caller holds the RCU read lock.
        unsafe { low_latency(self.curr(rcu)) }
    }

    /// C `walt_oem_rt_latency_sensitive(cpu_rq(cpu)->curr)`, which reads curr again.
    #[inline(always)]
    pub(crate) fn curr_latency_sensitive(self, rcu: &rcu::Guard) -> bool {
        // SAFETY: As for curr_low_latency(): the RCU read lock keeps curr allocated.
        unsafe { c::walt_rt_oem_latency_sensitive(self.curr(rcu)) }
    }

    /// C `walt_get_idle_exit_latency(cpu_rq(cpu))`: 0 when the CPU is not idle.
    #[inline(always)]
    pub(crate) fn idle_exit_latency(self, _rcu: &rcu::Guard) -> u32 {
        #[cfg(CONFIG_CPU_IDLE)]
        // SAFETY: Clang located the pointer, which idle_get_state() reads under RCU, as the
        // caller holds; cpuidle states are static driver data.
        unsafe {
            let state: *const u8 = self.rq_field(RQ_IDLE_STATE);
            if state.is_null() {
                0
            } else {
                state.add(IDLE_EXIT_LATENCY).cast::<u32>().read_volatile()
            }
        }
        #[cfg(not(CONFIG_CPU_IDLE))]
        0
    }

    /// C `cpu_rq(cpu)->rt.rt_nr_running`, read without the lock.
    #[inline(always)]
    pub(crate) fn rt_nr_running(self) -> u32 {
        // SAFETY: Clang located the unsigned int.
        unsafe { self.rq_field(RQ_RT_NR_RUNNING) }
    }

    /// C `cpu_rq(cpu)->rt.highest_prio.curr`, read without the lock.
    #[inline(always)]
    pub(crate) fn rt_prio(self) -> i32 {
        // SAFETY: Clang located the int.
        unsafe { self.rq_field(RQ_RT_PRIO_CURR) }
    }

    /// C `cpu_rq(cpu)->rt.highest_prio.next`, read without the lock.
    #[inline(always)]
    pub(crate) fn rt_next_prio(self) -> i32 {
        // SAFETY: Clang located the int.
        unsafe { self.rq_field(RQ_RT_PRIO_NEXT) }
    }

    /// C `task == cpu_rq(cpu)->stop`.
    #[inline(always)]
    pub(crate) fn is_stop(self, task: &Task) -> bool {
        // SAFETY: Clang located the pointer, which is only compared.
        let stop: *mut task_struct = unsafe { self.rq_field(RQ_STOP) };
        stop == task.as_ptr()
    }

    /// C `per_cpu(rt_task_arrival_time, cpu)`.
    #[inline(always)]
    pub(crate) fn arrival(self) -> &'static AtomicU64 {
        // SAFETY: A possible CPU's copy is permanent; C reads and writes it as a plain u64.
        unsafe { &*rt_task_arrival_time.slot(self.offset) }
    }

    /// This CPU's scratch mask for the lowest priority search (C
    /// `this_cpu_cpumask_var_ptr(walt_local_cpu_mask)`).
    #[inline(always)]
    pub(crate) fn local_mask(self) -> &'static Static {
        LOCAL_MASK.on(self.cpu)
    }
}

/// A task that RT placement looks at, with its WALT task data.
#[derive(Clone, Copy)]
pub(crate) struct RtTask<'a> {
    task: &'a Task,
    wts: *const c::walt_task_struct,
}

impl<'a> RtTask<'a> {
    #[inline(always)]
    pub(crate) fn new(task: &'a Task) -> Self {
        Self {
            task,
            // SAFETY: The borrow keeps the task allocated.
            wts: unsafe { vendor(task.as_ptr()) },
        }
    }

    #[inline(always)]
    pub(crate) fn task(self) -> &'a Task {
        self.task
    }

    /// C `task_util(p)`.
    #[inline(always)]
    pub(crate) fn util(self) -> usize {
        // SAFETY: The task's WALT data lives as long as the task; read as C reads it.
        unsafe { addr_of!((*self.wts).demand_scaled).read_volatile() as usize }
    }

    /// C `wts->reduce_mask`.
    #[inline(always)]
    pub(crate) fn reduce_mask(self) -> &'a Cpumask {
        // SAFETY: The task's WALT data lives as long as the task; `Cpumask` is opaque, so
        // racing writers are allowed.
        unsafe { Cpumask::as_ref(addr_of!((*self.wts).reduce_mask)) }
    }

    /// C `p->prio`, a plain read.
    #[inline(always)]
    pub(crate) fn prio(self) -> i32 {
        // SAFETY: The borrow keeps the task allocated; Clang located the int.
        unsafe {
            self.task
                .as_ptr()
                .cast::<u8>()
                .add(TASK_PRIO)
                .cast::<i32>()
                .read_volatile()
        }
    }

    /// C `cpupri_find_fitness(&task_rq(p)->rd->cpupri, p, p, mask,
    /// walt_rt_task_fits_capacity)`; fills `mask` when it returns nonzero.
    #[inline(always)]
    pub(crate) fn find_fitness(self, mask: &Static, _rcu: &rcu::Guard) -> c_int {
        // SAFETY: The borrow keeps the task allocated; the RCU read lock that _rcu proves keeps
        // the root domain of its runqueue, which cpupri reads; the mask is permanent and
        // opaque.
        unsafe { c::walt_rt_find_fitness(self.task.as_ptr(), mask.as_raw()) }
    }

    /// C `walt_find_and_choose_cluster_packing_cpu(0, p)`.
    #[inline(always)]
    pub(crate) fn packing_cpu(self) -> c_int {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { c::walt_rt_packing_cpu(self.task.as_ptr()) }
    }

    /// C `walt_oem_adjust_cluster_range()` then `walt_oem_rt_relaxed()`.
    #[inline(always)]
    pub(crate) fn oem_range(self, order: &mut c_int, end: &mut c_int, clusters: c_int) -> bool {
        // SAFETY: The borrow keeps the task allocated; the outputs are exclusive locals.
        unsafe { c::walt_rt_oem_range(self.task.as_ptr(), order, end, clusters) }
    }

    /// C `walt_oem_rt_prefer_clusters()`.
    #[inline(always)]
    pub(crate) fn oem_prefer_clusters(
        self,
        prefer: &mut Cpumask,
        order: &mut c_int,
        end: &mut c_int,
    ) {
        // SAFETY: The borrow keeps the task allocated; the outputs are exclusive locals.
        unsafe { c::walt_rt_oem_prefer_clusters(self.task.as_ptr(), prefer.as_raw(), order, end) };
    }

    /// C `walt_oem_trace_rt_cluster_range(p, &order, &end, NULL, NULL)`.
    #[inline(always)]
    pub(crate) fn oem_trace_range(self, order: &mut c_int, end: &mut c_int) {
        // SAFETY: The borrow keeps the task allocated; the outputs are exclusive locals.
        unsafe { c::walt_rt_oem_trace_range(self.task.as_ptr(), order, end) };
    }

    /// C `walt_oem_skip_rt_candidate(p, cpu)`.
    #[inline(always)]
    pub(crate) fn oem_skip(self, cpu: c_int) -> bool {
        // SAFETY: The borrow keeps the task allocated; the hook takes any CPU number.
        unsafe { c::walt_rt_oem_skip(self.task.as_ptr(), cpu) }
    }

    /// C `walt_oem_rt_excluded_cpus(p, mask)`.
    #[inline(always)]
    pub(crate) fn oem_excluded(self, cpus: &mut Cpumask) -> bool {
        // SAFETY: The borrow keeps the task allocated; the mask is an exclusive local.
        unsafe { c::walt_rt_oem_excluded(self.task.as_ptr(), cpus.as_raw()) }
    }

    /// C `!walt_oem_skip_rt_candidate(p, cpu) && !walt_oem_rt_skip_sync_cpu(p, cpu)`.
    #[inline(always)]
    pub(crate) fn oem_sync_cpu(self, cpu: c_int) -> bool {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { c::walt_rt_oem_sync_cpu(self.task.as_ptr(), cpu) }
    }

    /// C `walt_oem_rt_sync_rejected(p, cpu)`.
    #[inline(always)]
    pub(crate) fn oem_sync_rejected(self, cpu: c_int) -> bool {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { c::walt_rt_oem_sync_rejected(self.task.as_ptr(), cpu) }
    }

    /// C `walt_oem_prefer_unhalted_cpu(p)`.
    #[inline(always)]
    pub(crate) fn oem_unhalted(self) -> c_int {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { c::walt_rt_oem_unhalted(self.task.as_ptr()) }
    }

    /// C `if (trace_sched_select_task_rt_enabled()) walt_oem_task_preferred_cpus(p, mask)`.
    #[inline(always)]
    pub(crate) fn oem_trace_preferred(self, prefer: &mut Cpumask) {
        // SAFETY: The borrow keeps the task allocated; the mask is an exclusive local.
        unsafe { c::walt_rt_oem_trace_preferred(self.task.as_ptr(), prefer.as_raw()) };
    }
}

lunar::per_cpu! {
    LOCAL_MASK {
        type: Static,
        init: Static::new(),
    },
}

/// C `DEFINE_PER_CPU(u64, rt_task_arrival_time)`: the clock of the switch to this CPU's running
/// FIFO task, 0 when none runs. walt.c clears it too.
#[no_mangle]
#[link_section = ".data..percpu"]
static rt_task_arrival_time: PerCpuValue<AtomicU64> = PerCpuValue::new(AtomicU64::new(0));

/// C `rq->clock_task`, read by the tick without the runqueue lock: the tick has just updated
/// it.
#[inline(always)]
pub(crate) fn tick_clock_task(rq: &Rq) -> u64 {
    // SAFETY: The runqueue is live and Clang located the field; the u64 is read as C reads it.
    unsafe {
        rq.as_ptr()
            .cast::<u8>()
            .add(RQ_CLOCK_TASK)
            .cast::<u64>()
            .read_volatile()
    }
}

/// Prints the overrun of `curr`, the RT task that runs on `rq`, with `printk_deferred()` and
/// calls `BUG()` (C `long_running_rt_task_notifier()`).
pub(crate) fn long_running_report(rq: &Rq, curr: &Task, cpu: Cpu) {
    // SAFETY: The borrows keep the runqueue and the task allocated for the call.
    unsafe { c::walt_rt_long_running_report(rq.as_ptr().cast(), curr.as_ptr(), cpu.id() as u32) };
}

/// C `cpumask_test_cpu(cpu, mask)` for any CPU number: a CPU at or above `CONFIG_NR_CPUS` is not
/// in the mask.
#[inline(always)]
pub(crate) fn test(mask: &Cpumask, cpu: u32) -> bool {
    if cpu >= NR_CPUS {
        return false;
    }
    // SAFETY: The word holds bit `cpu` of the mask's CONFIG_NR_CPUS bits; volatile as C
    // test_bit().
    let word = unsafe {
        mask.as_raw()
            .cast::<usize>()
            .add((cpu / WORD_BITS) as usize)
            .read_volatile()
    };
    (word >> (cpu % WORD_BITS)) & 1 != 0
}

/// C `cpu_halted(cpu)` for any CPU number.
#[inline(always)]
pub(crate) fn halted(cpu: c_int) -> bool {
    test(super::halt::halted(), cpu as u32)
}

/// The CPUs of `mask` in the cluster `cluster` of the order `order` (C `for_each_cpu_and(cpu,
/// mask, &cpu_array[order][cluster])`); none when either index is not a cluster.
#[inline(always)]
pub(crate) fn cluster_cpus(
    mask: &Cpumask,
    order: c_int,
    cluster: c_int,
) -> impl Iterator<Item = Cpu> + '_ {
    let clusters = clusters();
    let row = if (0..clusters).contains(&order) && (0..clusters).contains(&cluster) {
        // SAFETY: WALT allocates num_sched_clusters rows of num_sched_clusters masks before it
        // registers the hooks and keeps them.
        unsafe {
            addr_of!(c::cpu_array)
                .read_volatile()
                .add(order as usize)
                .read()
                .add(cluster as usize)
                .cast_const()
        }
    } else {
        core::ptr::null()
    };
    let mut word = 0;
    let mut pending = 0usize;
    core::iter::from_fn(move || {
        if row.is_null() {
            return None;
        }
        while pending == 0 {
            if word == WORDS {
                return None;
            }
            // SAFETY: Both masks have WORDS words; the cluster mask is permanent.
            pending = unsafe {
                mask.as_raw()
                    .cast::<usize>()
                    .add(word as usize)
                    .read_volatile()
                    & row.cast::<usize>().add(word as usize).read_volatile()
            };
            word = word.wrapping_add(1);
        }
        let cpu = word
            .wrapping_sub(1)
            .wrapping_mul(WORD_BITS)
            .wrapping_add(pending.trailing_zeros());
        pending &= pending.wrapping_sub(1);
        // SAFETY: The clusters hold only possible CPUs.
        Some(unsafe { Cpu::from_id(cpu) })
    })
}

/// The number of clusters (C `num_sched_clusters`).
#[inline(always)]
pub(crate) fn clusters() -> c_int {
    // SAFETY: The C int is permanent; WALT publishes it before it registers the hooks.
    unsafe { addr_of!(c::num_sched_clusters).read_volatile() }
}

/// C `rt_boost_on_big()`.
#[inline(always)]
pub(crate) fn rt_boost_on_big() -> bool {
    // SAFETY: Both C scalars are permanent; they are read as C reads them.
    unsafe {
        addr_of!(c::sched_boost_type).read_volatile() == FULL_THROTTLE_BOOST
            && addr_of!(c::boost_policy).read_volatile() == BOOST_ON_BIG
    }
}

/// C `soc_feat(SOC_ENABLE_SILVER_RT_SPREAD_BIT)`.
#[inline(always)]
pub(crate) fn silver_rt_spread() -> bool {
    // SAFETY: The C flags are permanent; they are read as C reads them.
    unsafe { addr_of!(c::soc_flags).read_volatile() as usize & SILVER_RT_SPREAD != 0 }
}

/// C `sysctl_sched_sync_hint_enable`.
#[inline(always)]
pub(crate) fn sync_hint() -> bool {
    // SAFETY: The sysctl storage is permanent; it is read as C reads it.
    unsafe { addr_of!(c::sysctl_sched_sync_hint_enable).read_volatile() != 0 }
}

/// C `sysctl_sched_long_running_rt_task_ms`.
fn long_running_ms_slot() -> &'static AtomicU32 {
    // SAFETY: The sysctl storage is permanent and aligned; C and the proc core access it as a
    // plain unsigned int.
    unsafe { AtomicU32::from_ptr(addr_of_mut!(c::sysctl_sched_long_running_rt_task_ms)) }
}

#[inline(always)]
pub(crate) fn long_running_ms() -> u32 {
    long_running_ms_slot().load(Relaxed)
}

pub(crate) fn set_long_running_ms(value: u32) {
    long_running_ms_slot().store(value, Relaxed);
}

/// C `next->policy == SCHED_FIFO`.
#[inline(always)]
pub(crate) fn fifo(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated; Clang located the unsigned int.
    let policy = unsafe {
        task.as_ptr()
            .cast::<u8>()
            .add(TASK_POLICY)
            .cast::<u32>()
            .read_volatile()
    };
    policy == SCHED_FIFO
}

/// C `rq_clock_task(this_rq())`; the `sched_switch` probe calls it under this CPU's runqueue
/// lock, which the C function asserts.
#[inline(always)]
pub(crate) fn clock_task() -> u64 {
    // SAFETY: The function reads this CPU's permanent runqueue.
    unsafe { c::walt_rt_clock_task() }
}

/// The WALT data of `task` (C `android_task_vendor_data(p)`).
///
/// # Safety
/// `task` is an allocated task.
#[inline(always)]
unsafe fn vendor(task: *mut task_struct) -> *const c::walt_task_struct {
    if task.cast_const() == addr_of!(c::init_task) {
        addr_of!(c::vendor_data_pad).cast()
    } else {
        // SAFETY: GKI allocates the vendor data right after the task_struct.
        unsafe { task.cast::<u8>().add(TASK_SIZE).cast_const().cast() }
    }
}

/// C `walt_low_latency_task(p)`.
///
/// # Safety
/// `task` is an allocated task.
#[inline(always)]
unsafe fn low_latency(task: *mut task_struct) -> bool {
    // SAFETY: As the caller guarantees; the WALT data lives as long as the task.
    unsafe {
        let wts = vendor(task);
        let flags = addr_of!((*wts).low_latency).read_volatile();
        if flags == 0 {
            return false;
        }
        if flags & LOW_LATENCY_MASK != 0 {
            return true;
        }
        let threshold = addr_of!(c::sysctl_walt_low_latency_task_threshold).read_volatile();
        (addr_of!((*wts).demand_scaled).read_volatile() as usize) < threshold as usize
    }
}

/// C `cpu_busy_with_softirqs(cpu)`.
#[inline(always)]
pub(crate) fn busy_with_softirqs(cpu: c_int) -> bool {
    // SAFETY: The scheduler passes its previous CPU, a possible CPU, whose softirq state the
    // function reads.
    unsafe { c::walt_rt_busy_with_softirqs(cpu) }
}

/// C `available_idle_cpu(cpu)`.
#[inline(always)]
pub(crate) fn available_idle(cpu: c_int) -> bool {
    // SAFETY: The scheduler function takes a CPU that RT placement chose, a possible CPU.
    unsafe { c::available_idle_cpu(cpu) != 0 }
}

/// Clears `cpus` from the scratch mask `mask` (C `cpumask_andnot(mask, mask, cpus)` on a mask
/// that only this CPU uses), bit by bit with the mask's atomic clear.
pub(crate) fn clear_cpus(mask: &Static, cpus: &Cpumask) {
    for cpu in cpus.iter() {
        mask.clear(cpu);
    }
}

/// C `trace_sched_cpu_util(cpu, lowest_mask)`.
#[inline(always)]
pub(crate) fn trace_cpu_util(cpu: Cpu, mask: &Cpumask) {
    // SAFETY: The tracepoint reads the mask and the CPU's permanent state during the call.
    lunar::c_trace!(unsafe { c::rust_do_trace_sched_cpu_util(cpu.id(), mask.as_raw()) });
}

/// C `trace_sched_select_task_rt(p, fastpath, new_cpu, lowest_mask)`.
#[inline(always)]
pub(crate) fn trace_select(task: &Task, fastpath: c_int, cpu: c_int, mask: Option<&Cpumask>) {
    let mask = mask.map_or(core::ptr::null_mut(), Cpumask::as_raw);
    // SAFETY: The tracepoint reads the task, its WALT data and the mask (or NULL) during the
    // call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_select_task_rt(task.as_ptr(), fastpath, cpu, mask)
    });
}

/// C `trace_sched_rt_find_lowest_rq(p, fastpath, best_cpu, lowest_mask)`.
#[inline(always)]
pub(crate) fn trace_find_lowest(task: &Task, fastpath: c_int, cpu: c_int, mask: &Cpumask) {
    // SAFETY: The tracepoint reads the task, its WALT data and the mask during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_rt_find_lowest_rq(task.as_ptr(), fastpath, cpu, mask.as_raw())
    });
}

/// Registers the two placement hooks for good, ignoring failures as C did.
pub(crate) fn register_hooks() {
    static NONE: () = ();
    // SAFETY: WALT's one-shot initializer calls this after module init has returned, and WALT
    // never unloads: its probes and the static data stay. C registered the same probes with
    // NULL data.
    unsafe {
        let _ = register::<select_task_rq_rt::Hook>(&NONE);
        let _ = register::<find_lowest_rq::Hook>(&NONE);
    }
}

/// C `walt_rt_energy_aware_wake_cpu()`, exported with the OEM hooks: picks the RT target CPU
/// of `task` from `lowest_mask` into `*best_cpu`. walt_rt.c defines the C function of that
/// name, which calls this one: the export CRC comes from the C definition.
///
/// # Safety
/// `task` and `lowest_mask` stay valid for the call, under the RCU read lock or a lock that
/// keeps the task; `best_cpu` is an exclusive `int`.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_rt_energy_aware_wake_cpu_rust(
    task: *mut task_struct,
    lowest_mask: *mut raw_cpumask,
    ret: c_int,
    best_cpu: *mut c_int,
) {
    // SAFETY: As the caller guarantees.
    let (task, mask, best) = unsafe {
        (
            Task::from_raw(task),
            Cpumask::as_ref(lowest_mask),
            *best_cpu,
        )
    };
    let chosen = crate::rt::energy_aware_wake_cpu(task, mask, ret, best);
    if chosen != best {
        // SAFETY: As the caller guarantees.
        unsafe { *best_cpu = chosen };
    }
}

/// C `walt_rt_task_fits_capacity()`: the fitness callback of the lowest priority search. A C
/// trampoline of this name, which cpupri calls, calls it.
///
/// # Safety
/// `p` is a task that cpupri keeps for the call; `cpu` is a possible CPU of its search.
#[lunar::c_fn(walt_rt_task_fits_capacity)]
pub(crate) unsafe fn walt_rt_task_fits_capacity_rust(p: *mut task_struct, cpu: c_int) -> bool {
    #[cfg(CONFIG_UCLAMP_TASK)]
    {
        // SAFETY: As the caller guarantees; uclamp_eff_value() reads the task's clamps.
        let (min_cap, max_cap) = unsafe {
            (
                c::uclamp_eff_value(p, lunar::bindings::uclamp_id_UCLAMP_MIN) as u32,
                c::uclamp_eff_value(p, lunar::bindings::uclamp_id_UCLAMP_MAX) as u32,
            )
        };
        // SAFETY: cpupri passes a possible CPU.
        let cpu_cap = unsafe { Cpu::from_id(cpu as u32) }.capacity_orig() as u32;
        // SAFETY: As the caller guarantees; the OEM hooks take any CPU of the search.
        if unsafe { c::walt_rt_oem_capacity_reject(p, cpu) } {
            return false;
        }
        cpu_cap >= min_cap.min(max_cap)
    }
    #[cfg(not(CONFIG_UCLAMP_TASK))]
    {
        let _ = (p, cpu);
        true
    }
}

/// The proc handler of `sched_long_running_rt_task_ms`.
///
/// # Safety
/// The proc core calls it with the arguments of a `proc_handler` for the table entry in
/// `ffi/sysctl.rs` that names it.
#[no_mangle]
pub(super) unsafe extern "C" fn sched_long_running_rt_task_ms_handler(
    table: *const ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
) -> i32 {
    let parser = Some(Parser::UintMinMax);
    // SAFETY: The proc core provides exclusive staging storage and the registered table
    // retains the data, type and bounds for this handler's parser.
    let mut request = unsafe { Request::from_raw(table, write, buffer, len, pos, parser) };
    crate::rt::sched_long_running_rt_task_ms_handler(&mut request)
        .map_or_else(Error::to_errno, |()| 0)
}

/// C `walt_rt_init()`, from WALT's one-shot initialization work.
#[no_mangle]
pub(crate) extern "C" fn walt_rt_init() {
    crate::rt::init();
}

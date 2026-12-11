// SPDX-License-Identifier: GPL-2.0-only

//! The WALT state of tasks, CPU masks and performance domains that CFS task placement reads, its
//! OEM hooks and trace events, the `select_task_rq_fair` hook and the C entry points of the
//! placement and of the energy model.

use core::{
    cell::UnsafeCell,
    marker::{
        PhantomData,
        PhantomPinned, //
    },
    pin::Pin,
    ptr::{
        addr_of,
        addr_of_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicI32,
        Ordering::Relaxed, //
    }, //
};
use lunar::{
    bindings::{
        self as b,
        task_struct, //
    },
    cpu::{
        PossibleCpu,
        Slot, //
    },
    cpumask::{
        self,
        CpuId,
        Cpumask, //
    },
    em::Pd,
    ffi::{
        c_int,
        c_uint,
        c_ulong, //
    },
    sync::{
        rcu,
        read_once, //
    },
    task::{
        OnRq,
        Task, //
    },
    vendor_hook::register_restricted as register, //
};

use super::{
    generated as c,
    halt,
    lb::{
        self,
        Cpu,
        ReadSide, //
    },
    rt, //
};

/// Whether a C tracepoint is enabled (C `trace_<event>_enabled()`).
macro_rules! trace_enabled {
    ($key:path) => {{
        #[cfg(CONFIG_TRACEPOINTS)]
        let enabled = {
            // SAFETY: The key is the C tracepoint of the event, which the trace header defines
            // in this module; the kernel macro handles the static key layout.
            unsafe { lunar::jump_label::static_branch_unlikely!($key, b::tracepoint, key) }
        };
        #[cfg(not(CONFIG_TRACEPOINTS))]
        let enabled = false;
        enabled
    }};
}

/// Reads a scalar of WALT's C or Rust-defined global state once, as C reads it.
macro_rules! global {
    ($name:ident) => {
        // SAFETY: The global is permanent and aligned; C reads it without a lock.
        unsafe { addr_of!(c::$name).read_volatile() }
    };
}

/// C `WALT_NR_CPUS`, the length of WALT's per-CPU arrays.
pub(crate) const WALT_NR_CPUS: c_int = c::WALT_NR_CPUS as c_int;

/// C `MAX_CLUSTERS`.
pub(crate) const MAX_CLUSTERS: usize = c::MAX_CLUSTERS as usize;

/// C `TASK_BOOST_ON_MID`.
pub(crate) const BOOST_ON_MID: c_int = c::task_boost_type_TASK_BOOST_ON_MID as c_int;

/// C `SCHED_BOOST_ON_BIG`.
pub(crate) const BOOST_ON_BIG: c_int = c::walt_cfs_abi_WALT_CFS_BOOST_ON_BIG as c_int;

/// C `SOC_ENABLE_UCLAMP_BOOSTED_BIT`.
pub(crate) const UCLAMP_BOOSTED: usize = c::walt_cfs_abi_WALT_CFS_UCLAMP_BOOSTED as usize;

/// C `SOC_ENABLE_BOOST_TO_NEXT_CLUSTER_BIT`.
pub(crate) const BOOST_TO_NEXT_CLUSTER: usize =
    c::walt_cfs_abi_WALT_CFS_BOOST_TO_NEXT_CLUSTER as usize;

/// C `SOC_ENABLE_FT_BOOST_TO_ALL`.
pub(crate) const FT_BOOST_TO_ALL: usize = c::walt_cfs_abi_WALT_CFS_FT_BOOST_TO_ALL as usize;

/// C `BIT(12)`, the SoC feature of the low-priority fit and of the sync bias.
pub(crate) const LOW_PRIO_FIT: usize = c::walt_cfs_abi_WALT_CFS_LOW_PRIO_FIT as usize;

/// C `MAX_YIELD_CNT_PER_TASK_THR`.
pub(crate) const YIELD_THRESHOLD: u8 = c::walt_cfs_abi_WALT_CFS_YIELD_THRESHOLD as u8;

/// C `YIELD_CNT_MASK`.
pub(crate) const YIELD_CNT_MASK: u8 = c::walt_cfs_abi_WALT_CFS_YIELD_CNT_MASK as u8;

/// C `MIN_CONTIGUOUS_YIELDING_WINDOW`.
pub(crate) const YIELD_WINDOWS: u8 = c::walt_cfs_abi_WALT_CFS_YIELD_WINDOWS as u8;

/// C `SCHED_CAPACITY_SHIFT`.
pub(crate) const CAPACITY_SHIFT: u32 = c::walt_cfs_abi_WALT_CFS_CAPACITY_SHIFT;

const TASK_WAKING: u32 = c::walt_cfs_abi_WALT_CFS_TASK_WAKING;
const NR_CPUS: u32 = b::CONFIG_NR_CPUS;
const WORD_BITS: u32 = usize::BITS;
const WORDS: usize = NR_CPUS.div_ceil(WORD_BITS) as usize;

/// The bits of the last word that are CPUs (C `BITMAP_LAST_WORD_MASK(nr_cpumask_bits)`).
const LAST_WORD: usize = if NR_CPUS % WORD_BITS == 0 {
    usize::MAX
} else {
    (1 << (NR_CPUS % WORD_BITS)) - 1
};

const OEM_CONTEXT_SIZE: usize = c::walt_cfs_abi_WALT_CFS_OEM_CONTEXT_SIZE as usize;

// Offsets of the domain pointers, from Clang (ffi/cfs.h).
const RQ_RD: usize = c::walt_cfs_layout_LUNAR_WALT_CFS_RQ_RD as usize;
const RD_PD: usize = c::walt_cfs_layout_LUNAR_WALT_CFS_RD_PD as usize;
const PD_EM_PD: usize = c::walt_cfs_layout_LUNAR_WALT_CFS_PD_EM_PD as usize;
const PD_NEXT: usize = c::walt_cfs_layout_LUNAR_WALT_CFS_PD_NEXT as usize;

// Each read uses the size of the C field; a mask is C's cpumask_t; the OEM context fits the
// storage of `OemContext`.
const _: () = {
    use core::mem::{
        align_of,
        size_of, //
    };

    assert!(c::walt_cfs_layout_LUNAR_WALT_CFS_RQ_RD_SIZE as usize == size_of::<usize>());
    assert!(c::walt_cfs_layout_LUNAR_WALT_CFS_RD_PD_SIZE as usize == size_of::<usize>());
    assert!(c::walt_cfs_layout_LUNAR_WALT_CFS_PD_EM_PD_SIZE as usize == size_of::<usize>());
    assert!(c::walt_cfs_layout_LUNAR_WALT_CFS_PD_NEXT_SIZE as usize == size_of::<usize>());
    assert!(size_of::<Mask>() == size_of::<b::cpumask>());
    assert!(align_of::<Mask>() == align_of::<b::cpumask>());
    assert!(c::walt_cfs_abi_WALT_CFS_OEM_CONTEXT_ALIGN as usize <= align_of::<OemContext>());
};

/// The per-domain detail of an energy estimate for its trace event (C `struct
/// compute_energy_output`).
pub(crate) type EnergyOutput = c::compute_energy_output;

/// A CPU mask held by value (C `cpumask_t` on the stack), with C's operations over the first
/// `CONFIG_NR_CPUS` bits.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Mask {
    bits: [usize; WORDS],
}

impl Mask {
    /// C `CPU_MASK_NONE`.
    #[inline(always)]
    pub(crate) const fn new() -> Self {
        Self { bits: [0; WORDS] }
    }

    /// A copy of `mask` (C `cpumask_copy()`, or the source operand of `cpumask_and()`), each word
    /// read once.
    #[inline(always)]
    pub(crate) fn of(mask: &Cpumask) -> Self {
        let mut copy = Self::new();
        let words = mask.as_raw().cast::<usize>();
        for (index, word) in copy.bits.iter_mut().enumerate() {
            // SAFETY: The borrow keeps the mask, which has WORDS words; volatile as C's racy
            // reads of masks that others change.
            *word = unsafe { words.add(index).read_volatile() };
        }
        copy
    }

    /// Word `index`, without the bits past the last CPU, which C's operations ignore.
    #[inline(always)]
    fn word(&self, index: usize) -> usize {
        if index == WORDS - 1 {
            self.bits[index] & LAST_WORD
        } else {
            self.bits[index]
        }
    }

    /// C `cpumask_test_cpu(cpu, mask)`: false for a number that is not a CPU.
    #[inline(always)]
    pub(crate) fn test(&self, cpu: c_int) -> bool {
        match u32::try_from(cpu) {
            Ok(cpu) if cpu < NR_CPUS => {
                (self.bits[(cpu / WORD_BITS) as usize] >> (cpu % WORD_BITS)) & 1 != 0
            }
            _ => false,
        }
    }

    /// C `cpumask_set_cpu(cpu, mask)` on a mask that only this code uses; a number that is not a
    /// CPU, which C would write past the mask, is ignored.
    #[inline(always)]
    pub(crate) fn set(&mut self, cpu: c_int) {
        if let Ok(cpu) = u32::try_from(cpu) {
            if cpu < NR_CPUS {
                self.bits[(cpu / WORD_BITS) as usize] |= 1 << (cpu % WORD_BITS);
            }
        }
    }

    /// The first CPU at or after `start`, or `CONFIG_NR_CPUS` (C `cpumask_next(start - 1)`).
    #[inline(always)]
    fn next_from(&self, start: u32) -> u32 {
        let mut index = (start / WORD_BITS) as usize;
        if index >= WORDS {
            return NR_CPUS;
        }
        let mut word = self.word(index) & (usize::MAX << (start % WORD_BITS));
        loop {
            if word != 0 {
                let cpu = (index as u32)
                    .wrapping_mul(WORD_BITS)
                    .wrapping_add(word.trailing_zeros());
                return cpu.min(NR_CPUS);
            }
            index = index.wrapping_add(1);
            if index == WORDS {
                return NR_CPUS;
            }
            word = self.word(index);
        }
    }

    /// C `cpumask_first(mask)`: `CONFIG_NR_CPUS` (`small_cpumask_bits`) when the mask is empty.
    #[inline(always)]
    pub(crate) fn first(&self) -> c_int {
        self.next_from(0) as c_int
    }

    /// C `cpumask_weight(mask)`.
    #[inline(always)]
    pub(crate) fn weight(&self) -> u32 {
        (0..WORDS).fold(0, |sum: u32, index| {
            sum.wrapping_add(self.word(index).count_ones())
        })
    }

    /// C `cpumask_empty(mask)`.
    #[inline(always)]
    pub(crate) fn is_empty(&self) -> bool {
        (0..WORDS).all(|index| self.word(index) == 0)
    }

    /// C `cpumask_and(dst, self, other)`.
    #[inline(always)]
    pub(crate) fn and(&self, other: &Self) -> Self {
        let mut result = Self::new();
        for (index, word) in result.bits.iter_mut().enumerate() {
            *word = self.word(index) & other.word(index);
        }
        result
    }

    /// C `cpumask_andnot(dst, self, other)`.
    #[inline(always)]
    pub(crate) fn andnot(&self, other: &Self) -> Self {
        let mut result = Self::new();
        for (index, word) in result.bits.iter_mut().enumerate() {
            *word = self.word(index) & !other.word(index);
        }
        result
    }

    /// C `cpumask_intersects(self, other)`.
    #[inline(always)]
    pub(crate) fn intersects(&self, other: &Self) -> bool {
        (0..WORDS).any(|index| self.word(index) & other.word(index) != 0)
    }

    /// The CPUs of the mask in ascending order (C `for_each_cpu(cpu, mask)` over a mask that does
    /// not change meanwhile).
    #[inline(always)]
    pub(crate) fn cpus(self) -> impl Iterator<Item = c_int> {
        let mut next = 0;
        core::iter::from_fn(move || {
            let cpu = self.next_from(next);
            if cpu >= NR_CPUS {
                return None;
            }
            next = cpu.wrapping_add(1);
            Some(cpu as c_int)
        })
    }

    /// C `cpumask_bits(mask)[0]`, as the trace events record it.
    #[inline(always)]
    pub(crate) fn first_word(&self) -> c_ulong {
        self.bits[0] as c_ulong
    }

    /// The mask as C's `struct cpumask`.
    #[inline(always)]
    pub(crate) fn as_cpumask(&self) -> &Cpumask {
        // SAFETY: A mask has the layout of struct cpumask (asserted above); the borrow keeps it.
        unsafe { Cpumask::as_ref(addr_of!(*self).cast()) }
    }

    #[inline(always)]
    fn as_raw(&mut self) -> *mut b::cpumask {
        addr_of_mut!(*self).cast()
    }
}

/// The WALT data of a task that CFS placement looks at (C `android_task_vendor_data(p)`).
#[derive(Clone, Copy)]
pub(crate) struct Wts<'a> {
    wts: *const c::walt_task_struct,
    _task: PhantomData<&'a Task>,
}

impl<'a> Wts<'a> {
    #[inline(always)]
    pub(crate) fn of(task: &'a Task) -> Self {
        let p = task.as_ptr().cast_const();
        let wts = if core::ptr::eq(p, addr_of!(c::init_task)) {
            addr_of!(c::vendor_data_pad).cast()
        } else {
            // SAFETY: GKI allocates the vendor data right after each task_struct but init_task's;
            // the borrow keeps the task.
            unsafe { p.add(1).cast() }
        };
        Self {
            wts,
            _task: PhantomData,
        }
    }

    /// C `wts->unfilter`.
    #[inline(always)]
    pub(crate) fn unfilter(self) -> u32 {
        // SAFETY: The task's WALT data lives as long as the task; read as C reads it.
        unsafe { addr_of!((*self.wts).unfilter).read_volatile() }
    }

    /// C `wts->pipeline_cpu`.
    #[inline(always)]
    pub(crate) fn pipeline_cpu(self) -> c_int {
        // SAFETY: As for unfilter().
        unsafe { addr_of!((*self.wts).pipeline_cpu).read_volatile() }
    }

    /// C `wts->yield_state`.
    #[inline(always)]
    pub(crate) fn yield_state(self) -> u8 {
        // SAFETY: As for unfilter().
        unsafe { addr_of!((*self.wts).yield_state).read_volatile() }
    }

    /// C `wts->wake_up_idle`.
    #[inline(always)]
    pub(crate) fn wake_up_idle(self) -> bool {
        // SAFETY: As for unfilter().
        unsafe { addr_of!((*self.wts).wake_up_idle).read_volatile() }
    }

    /// C `wts->prev_window`.
    #[inline(always)]
    pub(crate) fn prev_window(self) -> u32 {
        // SAFETY: As for unfilter().
        unsafe { addr_of!((*self.wts).prev_window).read_volatile() }
    }

    /// C `wts->prev_window_cpu[cpu]`; panics for a CPU past `WALT_NR_CPUS`, where C's bounds
    /// check traps.
    #[inline(always)]
    pub(crate) fn prev_window_cpu(self, cpu: usize) -> u32 {
        // SAFETY: As for unfilter(); the index is checked against the array.
        unsafe { addr_of!((*self.wts).prev_window_cpu[cpu]).read_volatile() }
    }

    /// C `wts->demand`.
    #[inline(always)]
    pub(crate) fn demand(self) -> u32 {
        // SAFETY: As for unfilter().
        unsafe { addr_of!((*self.wts).demand).read_volatile() }
    }
}

/// The OEM hooks' state of one candidate search (C `struct walt_oem_candidate_context`), zeroed
/// as C's `= {0}`. The hooks keep pointers into it, so the search pins it where it declares it.
#[repr(C, align(8))]
pub(crate) struct OemContext {
    bytes: UnsafeCell<[u8; OEM_CONTEXT_SIZE]>,
    _pinned: PhantomPinned,
}

impl OemContext {
    #[inline(always)]
    pub(crate) const fn new() -> Self {
        Self {
            bytes: UnsafeCell::new([0; OEM_CONTEXT_SIZE]),
            _pinned: PhantomPinned,
        }
    }

    /// C `walt_oem_init_fair_search(p, &context, start_cpu, order_index, end_index,
    /// min_util)`: the CPUs that the OEM prefers, if any.
    #[inline(always)]
    pub(crate) fn init_search<'a>(
        self: Pin<&'a Self>,
        task: &Task,
        start_cpu: c_int,
        order_index: c_int,
        end_index: c_int,
        min_util: usize,
    ) -> Option<Preferred<'a>> {
        // SAFETY: The borrow keeps the task; the context is zeroed storage of the C struct that
        // stays in place for 'a.
        let mask = unsafe {
            c::walt_cfs_oem_init_search(
                task.as_ptr(),
                self.bytes.get().cast(),
                start_cpu,
                order_index,
                end_index,
                min_util as c_ulong,
            )
        };
        NonNull::new(mask.cast_mut()).map(|mask| Preferred {
            mask,
            _context: PhantomData,
        })
    }

    /// C `walt_oem_fair_fastpath(p, &context)`.
    #[inline(always)]
    pub(crate) fn fastpath(self: Pin<&Self>, task: &Task) -> c_int {
        // SAFETY: As for init_search().
        unsafe { c::walt_cfs_oem_fastpath(task.as_ptr(), self.bytes.get().cast()) }
    }

    /// C `walt_oem_trace_select_cpu(p, chosen_cpu, &context)`.
    #[inline(always)]
    pub(crate) fn trace_select(self: Pin<&Self>, task: &Task, cpu: c_int) {
        // SAFETY: As for init_search().
        unsafe {
            c::walt_cfs_oem_trace_select(task.as_ptr(), cpu, self.bytes.get().cast_const().cast())
        };
    }
}

/// The CPUs that the OEM prefers for one search, which `walt_oem_init_fair_search()` returned.
#[derive(Clone, Copy)]
pub(crate) struct Preferred<'a> {
    mask: NonNull<b::cpumask>,
    _context: PhantomData<&'a OemContext>,
}

impl Preferred<'_> {
    /// C `cpumask_test_cpu(cpu, preferred_cpus)`, read now as C reads it.
    #[inline(always)]
    pub(crate) fn test(self, cpu: c_int) -> bool {
        // SAFETY: The hook returns its scratch mask in the context or a mask that outlives the
        // search, which runs under the RCU read lock; `Cpumask` is opaque, so racing writers are
        // allowed.
        rt::test(unsafe { Cpumask::as_ref(self.mask.as_ptr()) }, cpu as u32)
    }
}

/// The root domain of a CPU's runqueue (C `cpu_rq(cpu)->rd`), kept by the read side it was read
/// on.
#[derive(Clone, Copy)]
pub(crate) struct RootDomain<'a> {
    rd: *const u8,
    _side: PhantomData<ReadSide<'a>>,
}

impl<'a> RootDomain<'a> {
    /// C `cpu_rq(cpu)->rd`.
    #[inline(always)]
    pub(crate) fn of(cpu: Cpu, _side: ReadSide<'a>) -> Self {
        // SAFETY: The runqueue is permanent; Clang located this pointer (asserted above).
        let rd = unsafe { read_once::read_word::<RQ_RD>(cpu.rq().as_ptr().cast()) };
        Self {
            rd: rd as *const u8,
            _side: PhantomData,
        }
    }

    /// C `rcu_dereference(rd->pd)`: the first performance domain, if any.
    #[inline(always)]
    pub(crate) fn pd<'g>(self, _rcu: &'g rcu::Guard) -> Option<PerfDomain<'g>> {
        if self.rd.is_null() {
            return None;
        }
        // SAFETY: The read side keeps the root domain, which is freed after a grace period;
        // Clang located the pointer, which C reads with rcu_dereference().
        let pd = unsafe { read_once::read_word::<RD_PD>(self.rd) };
        NonNull::new(pd as *mut u8).map(|pd| PerfDomain {
            pd,
            _rcu: PhantomData,
        })
    }
}

/// A performance domain of a root domain (C `struct perf_domain`), kept by the RCU read lock.
#[derive(Clone, Copy)]
pub(crate) struct PerfDomain<'g> {
    pd: NonNull<u8>,
    _rcu: PhantomData<&'g rcu::Guard>,
}

impl<'g> PerfDomain<'g> {
    /// C `pd->em_pd`.
    #[inline(always)]
    pub(crate) fn em(self) -> Option<&'static Pd> {
        // SAFETY: The RCU read lock keeps the domain; Clang located the pointer.
        let em = unsafe { read_once::read_word::<PD_EM_PD>(self.pd.as_ptr()) } as *const Pd;
        // SAFETY: A CPU's energy model domain is never freed, and `Pd` is a transparent wrapper
        // of struct em_perf_domain.
        unsafe { em.as_ref() }
    }

    /// C `pd->next`.
    #[inline(always)]
    pub(crate) fn next(self) -> Option<Self> {
        // SAFETY: The RCU read lock keeps the list; Clang located the pointer.
        let next = unsafe { read_once::read_word::<PD_NEXT>(self.pd.as_ptr()) };
        NonNull::new(next as *mut u8).map(|pd| Self {
            pd,
            _rcu: PhantomData,
        })
    }
}

/// The arguments of `trace_sched_find_best_target()` after the task.
pub(crate) struct BestTargetTrace {
    pub(crate) min_util: usize,
    pub(crate) start_cpu: c_int,
    pub(crate) candidates: c_ulong,
    pub(crate) most_spare_cap: c_int,
    pub(crate) order_index: c_int,
    pub(crate) end_index: c_int,
    pub(crate) skip: c_int,
    pub(crate) most_spare_rq_cpu: c_int,
    pub(crate) cpu_rq_runnable_cnt: c_uint,
}

/// The arguments of `trace_sched_task_util()` after the task.
pub(crate) struct TaskUtilTrace {
    pub(crate) candidates: c_ulong,
    pub(crate) best_energy_cpu: c_int,
    pub(crate) sync: bool,
    pub(crate) need_idle: c_int,
    pub(crate) fastpath: c_int,
    pub(crate) start_t: u64,
    pub(crate) uclamp_boosted: bool,
    pub(crate) start_cpu: c_int,
    pub(crate) yield_cnt: c_int,
}

/// The CPU this code runs on (C `smp_processor_id()`, without its preemption check).
#[inline(always)]
pub(crate) fn this_cpu() -> Cpu {
    // SAFETY: The CPU that runs this is possible.
    Cpu::new(unsafe { PossibleCpu::new_unchecked(CpuId::current().as_u32()) })
}

/// C `cpu_active(cpu)` for any CPU number.
#[inline(always)]
pub(crate) fn active(cpu: c_int) -> bool {
    rt::test(cpumask::active(), cpu as u32)
}

/// C `cpu_halted(cpu)` for any CPU number.
#[inline(always)]
pub(crate) fn halted(cpu: c_int) -> bool {
    rt::halted(cpu)
}

/// C `cpu_partial_halted(cpu)` for any CPU number.
#[inline(always)]
pub(crate) fn partly_halted(cpu: c_int) -> bool {
    rt::test(halt::partly_halted(), cpu as u32)
}

/// C `cpumask_test_cpu(cpu, &part_haltable_cpus)`.
#[inline(always)]
pub(crate) fn part_haltable(cpu: c_int) -> bool {
    // SAFETY: The mask is permanent; `Cpumask` is opaque, so racing writers are allowed.
    let mask = unsafe { Cpumask::as_ref(addr_of!(c::part_haltable_cpus)) };
    rt::test(mask, cpu as u32)
}

/// C `cpumask_test_cpu(cpu, p->cpus_ptr)`.
#[inline(always)]
pub(crate) fn allowed(task: &Task, cpu: c_int) -> bool {
    rt::test(task.cpus_ptr(), cpu as u32)
}

/// C `cpus_for_pipeline`.
#[inline(always)]
pub(crate) fn pipeline_cpus() -> Mask {
    // SAFETY: The mask is permanent; `Cpumask` is opaque, so racing writers are allowed.
    Mask::of(unsafe { Cpumask::as_ref(addr_of!(c::cpus_for_pipeline)) })
}

/// C `cpu_online_mask`.
#[inline(always)]
pub(crate) fn online() -> Mask {
    Mask::of(cpumask::online())
}

/// C `cpu_active_mask`.
#[inline(always)]
pub(crate) fn active_cpus() -> Mask {
    Mask::of(cpumask::active())
}

/// Whether WALT has built `cpu_array` (C `cpu_array != NULL`).
#[inline(always)]
pub(crate) fn cpu_array_built() -> bool {
    // SAFETY: The pointer is permanent once WALT has built the array.
    !unsafe { addr_of!(c::cpu_array).read_volatile() }.is_null()
}

/// C `cpu_array[order][index]`, or an empty mask when the array is not built or either index is
/// not a cluster (C reads past the array then).
#[inline(always)]
pub(crate) fn cluster_mask(order: c_int, index: c_int) -> Mask {
    let clusters = lb::clusters();
    if !(0..clusters).contains(&order) || !(0..clusters).contains(&index) || !cpu_array_built() {
        return Mask::new();
    }
    Mask::of(lb::cpu_array(order as usize, index as usize))
}

/// C `sched_cluster[index]->cpus`; panics for an index past `WALT_NR_CPUS`, where C's bounds
/// check traps.
#[inline(always)]
pub(crate) fn sched_cluster_cpus(index: c_int) -> Mask {
    // SAFETY: The array is permanent; the index is checked against it.
    let cluster = unsafe { addr_of!(c::sched_cluster[index as usize]).read_volatile() };
    if cluster.is_null() {
        return Mask::new();
    }
    // SAFETY: Clusters are permanent once WALT has published them; `Cpumask` is opaque.
    Mask::of(unsafe { Cpumask::as_ref(addr_of!((*cluster).cpus)) })
}

/// C `cpu_l2_sibling[cpu]`, -1 for none; panics for a CPU past `WALT_NR_CPUS`, where C's bounds
/// check traps.
#[inline(always)]
pub(crate) fn l2_sibling(cpu: Cpu) -> c_int {
    // SAFETY: The array is permanent; the index is checked against it.
    unsafe { addr_of!(c::cpu_l2_sibling[cpu.raw() as usize]).read_volatile() }
}

/// C `available_idle_cpu(cpu)` for any CPU number: false for one that is not possible.
#[inline(always)]
pub(crate) fn idle(cpu: c_int) -> bool {
    Cpu::from_raw(cpu).is_some_and(Cpu::idle)
}

/// C `soc_feat(feat)`.
#[inline(always)]
pub(crate) fn soc_feat(feat: usize) -> bool {
    global!(soc_flags) as usize & feat != 0
}

/// C `sysctl_sched_many_wakeup_threshold`.
#[inline(always)]
pub(crate) fn many_wakeup_threshold() -> c_uint {
    global!(sysctl_sched_many_wakeup_threshold)
}

/// C `sysctl_walt_rtg_cfs_boost_prio`.
#[inline(always)]
pub(crate) fn rtg_cfs_boost_prio() -> c_uint {
    global!(sysctl_walt_rtg_cfs_boost_prio)
}

/// C `sysctl_sched_suppress_region2`.
#[inline(always)]
pub(crate) fn suppress_region2() -> bool {
    global!(sysctl_sched_suppress_region2) != 0
}

/// C `sysctl_sched_asymcap_boost`.
#[inline(always)]
pub(crate) fn asymcap_boost() -> bool {
    global!(sysctl_sched_asymcap_boost) != 0
}

/// C `sysctl_sched_min_task_util_for_uclamp`.
#[inline(always)]
pub(crate) fn min_task_util_for_uclamp() -> c_uint {
    global!(sysctl_sched_min_task_util_for_uclamp)
}

/// C `sysctl_em_inflate_pct`.
#[inline(always)]
pub(crate) fn em_inflate_pct() -> c_uint {
    global!(sysctl_em_inflate_pct)
}

/// C `sysctl_em_inflate_thres`.
#[inline(always)]
pub(crate) fn em_inflate_thres() -> c_uint {
    global!(sysctl_em_inflate_thres)
}

/// C `walt_scale_demand_divisor`.
#[inline(always)]
pub(crate) fn scale_divisor() -> c_uint {
    global!(walt_scale_demand_divisor)
}

/// C `soc_cluster_freq_table_size[id]`; panics for an id past `MAX_CLUSTERS`, where C's bounds
/// check traps.
#[inline(always)]
pub(crate) fn freq_table_size(id: usize) -> c_uint {
    // SAFETY: The array is permanent; the configuration writes it in WALT's initialization; the
    // index is checked against it.
    unsafe { addr_of!(c::soc_cluster_freq_table_size[id]).read_volatile() }
}

/// C `soc_cluster_freq_table[id][index]`; panics past either bound, where C's bounds check traps.
#[inline(always)]
pub(crate) fn freq_table(id: usize, index: usize) -> c_uint {
    // SAFETY: As for freq_table_size().
    unsafe { addr_of!(c::soc_cluster_freq_table[id][index]).read_volatile() }
}

/// C `p->prio`, a plain load as C's, not the out-of-line read of `Task::priority()`.
#[inline(always)]
pub(crate) fn prio(task: &Task) -> c_int {
    rt::RtTask::new(task).prio()
}

/// C `READ_ONCE(p->__state) == TASK_WAKING`.
#[inline(always)]
pub(crate) fn waking(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { addr_of!((*task.as_ptr()).__state).read_volatile() == TASK_WAKING }
}

/// C `READ_ONCE(p->se.avg.last_update_time)`.
#[inline(always)]
pub(crate) fn last_update_time(task: &Task) -> u64 {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { addr_of!((*task.as_ptr()).se.avg.last_update_time).read_volatile() }
}

/// C `task_is_runnable(p)` (`p->on_rq && !p->se.sched_delayed`).
#[inline(always)]
pub(crate) fn runnable(task: &Task) -> bool {
    task.on_rq() != OnRq::No && !lb::delayed(task)
}

/// C `p->wake_q_count`, then `p->wake_q_count = 0`: plain racy accesses in C, which the wakeup
/// that queued the task writes too.
#[inline(always)]
pub(crate) fn take_wake_q_count(task: &Task) -> c_int {
    // SAFETY: The borrow keeps the task allocated; the int is aligned, and C accesses it as one
    // scalar.
    let count = unsafe { AtomicI32::from_ptr(addr_of_mut!((*task.as_ptr()).wake_q_count)) };
    let value = count.load(Relaxed);
    count.store(0, Relaxed);
    value
}

/// C `uclamp_eff_value(p, UCLAMP_MIN)`.
#[inline(always)]
pub(crate) fn uclamp_min(task: &Task) -> usize {
    #[cfg(CONFIG_UCLAMP_TASK)]
    let value = {
        // SAFETY: The borrow keeps the task allocated; the function reads its clamps.
        unsafe { c::uclamp_eff_value(task.as_ptr(), b::uclamp_id_UCLAMP_MIN) as usize }
    };
    #[cfg(not(CONFIG_UCLAMP_TASK))]
    let value = {
        let _ = task;
        0
    };
    value
}

/// C `uclamp_eff_value(p, UCLAMP_MAX)`.
#[inline(always)]
pub(crate) fn uclamp_max(task: &Task) -> usize {
    #[cfg(CONFIG_UCLAMP_TASK)]
    let value = {
        // SAFETY: The borrow keeps the task allocated; the function reads its clamps.
        unsafe { c::uclamp_eff_value(task.as_ptr(), b::uclamp_id_UCLAMP_MAX) as usize }
    };
    #[cfg(not(CONFIG_UCLAMP_TASK))]
    let value = {
        let _ = task;
        1 << CAPACITY_SHIFT
    };
    value
}

/// C `wake_to_idle()`'s half for the waker: `current`'s `wake_up_idle`.
#[inline(always)]
pub(crate) fn current_wake_up_idle() -> bool {
    // SAFETY: The helper reads the running task's WALT data.
    unsafe { c::walt_cfs_current_wake_up_idle() }
}

/// C `(wake_flags & WF_SYNC) && !(current->flags & PF_EXITING)`.
#[inline(always)]
pub(crate) fn sync(wake_flags: c_int) -> bool {
    // SAFETY: The helper reads the running task's flags.
    unsafe { c::walt_cfs_sync(wake_flags) }
}

/// C `task_fits_capacity(p, cpu)`.
#[inline(always)]
pub(crate) fn fits_capacity(task: &Task, cpu: Cpu) -> bool {
    // SAFETY: The borrow keeps the task allocated; the helper takes the RCU read lock for the
    // task's group.
    unsafe { c::walt_cfs_task_fits_capacity(task.as_ptr(), cpu.raw()) }
}

/// C `task_boost_policy(p)`.
#[inline(always)]
pub(crate) fn boost_policy(task: &Task) -> c_int {
    // SAFETY: As for fits_capacity().
    unsafe { c::walt_cfs_task_boost_policy(task.as_ptr()) }
}

/// C `task_sched_boost(p)`.
#[inline(always)]
pub(crate) fn sched_boost(task: &Task) -> bool {
    // SAFETY: As for fits_capacity().
    unsafe { c::walt_cfs_task_sched_boost(task.as_ptr()) }
}

/// C `walt_find_and_choose_cluster_packing_cpu(start_cpu, p)`: -1 for none.
#[inline(always)]
pub(crate) fn packing_cpu(start_cpu: Cpu, task: &Task) -> c_int {
    // SAFETY: The borrow keeps the task allocated; the start CPU is possible.
    unsafe { c::walt_cfs_packing_cpu(start_cpu.raw(), task.as_ptr()) }
}

/// C `walt_pipeline_low_latency_task(cpu_rq(cpu)->curr)`: false before the CPU has a task.
#[inline(always)]
pub(crate) fn curr_pipeline_low_latency(cpu: Cpu, side: ReadSide<'_>) -> bool {
    cpu.curr(side).is_some_and(lb::pipeline_low_latency)
}

/// C `walt_oem_select_task_rq_fair(p, prev_cpu, sd_flag, wake_flags, &target_cpu)`.
#[inline(always)]
pub(crate) fn oem_select(
    task: &Task,
    prev_cpu: c_int,
    sd_flag: c_int,
    wake_flags: c_int,
    target_cpu: &mut c_int,
) {
    // SAFETY: The borrow keeps the task allocated; the output is an exclusive local.
    unsafe { c::walt_cfs_oem_select(task.as_ptr(), prev_cpu, sd_flag, wake_flags, target_cpu) };
}

/// C `walt_oem_adjust_wake_idle(p, &need_idle)`.
#[inline(always)]
pub(crate) fn oem_wake_idle(task: &Task, need_idle: &mut bool) {
    // SAFETY: The borrow keeps the task allocated; the output is an exclusive local.
    unsafe { c::walt_cfs_oem_wake_idle(task.as_ptr(), need_idle) };
}

/// C `walt_oem_task_prefers_cpu(p, cpu)`.
#[inline(always)]
pub(crate) fn oem_prefers(task: &Task, cpu: c_int) -> bool {
    // SAFETY: The borrow keeps the task allocated; the hook takes any CPU number.
    unsafe { c::walt_cfs_oem_prefers_cpu(task.as_ptr(), cpu) }
}

/// C `walt_oem_task_preferred_cpus(p, &mask)`.
#[inline(always)]
pub(crate) fn oem_preferred_cpus(task: &Task, mask: &mut Mask) {
    // SAFETY: The borrow keeps the task allocated; the mask is an exclusive local.
    unsafe { c::walt_cfs_oem_preferred_cpus(task.as_ptr(), mask.as_raw()) };
}

/// C `walt_oem_select_exclusive_cpu(p)`.
#[inline(always)]
pub(crate) fn oem_exclusive_cpu(task: &Task) -> c_int {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_cfs_oem_exclusive_cpu(task.as_ptr()) }
}

/// C `walt_oem_select_dedicated_cpu(p)`.
#[inline(always)]
pub(crate) fn oem_dedicated_cpu(task: &Task) -> c_int {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_cfs_oem_dedicated_cpu(task.as_ptr()) }
}

/// C `walt_oem_dedicated_task(p)`.
#[inline(always)]
pub(crate) fn oem_dedicated_task(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_cfs_oem_dedicated_task(task.as_ptr()) }
}

/// C `walt_oem_dedicated_task(cpu_rq(cpu)->curr)`.
#[inline(always)]
pub(crate) fn oem_dedicated_curr(cpu: Cpu, _side: ReadSide<'_>) -> bool {
    // SAFETY: The read side keeps the runqueue's current task allocated; C passes the pointer
    // as it reads it.
    unsafe { c::walt_cfs_oem_dedicated_task(cpu.rq().curr_ptr()) }
}

/// C `walt_oem_skip_pipeline_placement()`.
#[inline(always)]
pub(crate) fn oem_skip_pipeline() -> bool {
    // SAFETY: The hook reads OEM state only.
    unsafe { c::walt_cfs_oem_skip_pipeline() }
}

/// C `walt_oem_busy_pipeline_cpu(prev_cpu)`.
#[inline(always)]
pub(crate) fn oem_busy_pipeline_cpu(prev_cpu: c_int) -> c_int {
    // SAFETY: The hook takes any CPU number.
    unsafe { c::walt_cfs_oem_busy_pipeline_cpu(prev_cpu) }
}

/// C `walt_oem_storage_boost_disabled()`.
#[inline(always)]
pub(crate) fn oem_storage_boost_disabled() -> bool {
    // SAFETY: The hook reads OEM state only.
    unsafe { c::walt_cfs_oem_storage_boost_disabled() }
}

/// C `walt_oem_trace_fair_cluster_range(p, &order, &end, &energy_eval, &handled)`.
#[inline(always)]
pub(crate) fn oem_trace_range(
    task: &Task,
    order: &mut c_int,
    end: &mut c_int,
    energy_eval: &mut bool,
    handled: &mut bool,
) {
    // SAFETY: The borrow keeps the task allocated; the outputs are exclusive.
    unsafe { c::walt_cfs_oem_trace_range(task.as_ptr(), order, end, energy_eval, handled) };
}

/// C `walt_oem_adjust_cluster_range(p, &order, &end, nr_clusters, &handled, &energy_eval)`.
#[inline(always)]
pub(crate) fn oem_adjust_range(
    task: &Task,
    order: &mut c_int,
    end: &mut c_int,
    nr_clusters: c_int,
    handled: &mut bool,
    energy_eval: &mut bool,
) {
    // SAFETY: The borrow keeps the task allocated; the outputs are exclusive.
    unsafe {
        c::walt_cfs_oem_adjust_range(task.as_ptr(), order, end, nr_clusters, handled, energy_eval)
    };
}

/// C `walt_oem_trace_select_cpu_fastpath(p, start_cpu, &new_cpu)`.
#[inline(always)]
pub(crate) fn oem_trace_fastpath(task: &Task, start_cpu: c_int, new_cpu: &mut c_int) {
    // SAFETY: The borrow keeps the task allocated; the output is an exclusive local.
    unsafe { c::walt_cfs_oem_trace_fastpath(task.as_ptr(), start_cpu, new_cpu) };
}

/// C `walt_oem_fair_excluded_cpus(&mask)`.
#[inline(always)]
pub(crate) fn oem_excluded_cpus(mask: &mut Mask) -> bool {
    // SAFETY: The mask is an exclusive local.
    unsafe { c::walt_cfs_oem_excluded_cpus(mask.as_raw()) }
}

/// C `walt_oem_skip_fair_candidate(p, cpu, &skip)`.
#[inline(always)]
pub(crate) fn oem_skip_candidate(task: &Task, cpu: c_int, skip: &mut bool) -> bool {
    // SAFETY: The borrow keeps the task allocated; the output is exclusive.
    unsafe { c::walt_cfs_oem_skip_candidate(task.as_ptr(), cpu, skip) }
}

/// C `walt_oem_prefer_candidates(p, candidates, &preferred)`.
#[inline(always)]
pub(crate) fn oem_prefer_candidates(task: &Task, candidates: &mut Mask, preferred: &mut Mask) {
    // SAFETY: The borrow keeps the task allocated; both masks are exclusive.
    unsafe {
        c::walt_cfs_oem_prefer_candidates(task.as_ptr(), candidates.as_raw(), preferred.as_raw())
    };
}

/// C `walt_oem_replace_halted_prev(cpu)`.
#[inline(always)]
pub(crate) fn oem_replace_halted_prev(cpu: c_int) -> bool {
    // SAFETY: The hook takes any CPU number.
    unsafe { c::walt_cfs_oem_replace_halted_prev(cpu) }
}

/// C `walt_oem_begin_placement_trace(&mask)`.
#[inline(always)]
pub(crate) fn oem_begin_trace(mask: &Mask) -> c_ulong {
    // SAFETY: The hook reads the mask during the call.
    unsafe { c::walt_cfs_oem_begin_trace(addr_of!(*mask).cast()) }
}

/// C `walt_oem_end_placement_trace(saved)`.
#[inline(always)]
pub(crate) fn oem_end_trace(saved: c_ulong) {
    // SAFETY: The hook restores the state that begin returned.
    unsafe { c::walt_cfs_oem_end_trace(saved) };
}

/// C `sched_clock()`; a Rust function named after the C one would keep the C one out of the
/// bindings.
#[inline(always)]
pub(crate) fn now() -> u64 {
    // SAFETY: The clock reads no caller state.
    unsafe { c::sched_clock() }
}

/// C `trace_sched_task_util_enabled()`.
#[inline(always)]
pub(crate) fn task_util_trace_enabled() -> bool {
    trace_enabled!(c::__tracepoint_sched_task_util)
}

/// C `trace_sched_compute_energy_enabled()`.
#[inline(always)]
pub(crate) fn compute_energy_trace_enabled() -> bool {
    trace_enabled!(c::__tracepoint_sched_compute_energy)
}

/// C `struct compute_energy_output output = {0}`.
#[inline(always)]
pub(crate) const fn energy_output() -> EnergyOutput {
    EnergyOutput {
        sum_util: [0; MAX_CLUSTERS],
        max_util: [0; MAX_CLUSTERS],
        cost: [0; MAX_CLUSTERS],
        cluster_first_cpu: [0; MAX_CLUSTERS],
    }
}

/// C `trace_sched_find_best_target(p, min_util, start_cpu, candidates, most_spare_cap,
/// order_index, end_index, skip, most_spare_rq_cpu, cpu_rq_runnable_cnt)`.
#[inline(always)]
pub(crate) fn trace_find_best_target(task: &Task, args: &BestTargetTrace) {
    let p = task.as_ptr();
    // SAFETY: The tracepoint reads the task during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_find_best_target(
            p,
            args.min_util as c_ulong,
            args.start_cpu,
            args.candidates,
            args.most_spare_cap,
            args.order_index,
            args.end_index,
            args.skip,
            args.most_spare_rq_cpu,
            args.cpu_rq_runnable_cnt,
        )
    });
}

/// C `trace_sched_compute_energy(p, eval_cpu, eval_energy, prev_energy, best_energy,
/// best_energy_cpu, &output)`.
#[inline(always)]
pub(crate) fn trace_compute_energy(
    task: &Task,
    eval_cpu: c_int,
    energies: [usize; 3],
    best_energy_cpu: c_ulong,
    output: &EnergyOutput,
) {
    let p = task.as_ptr();
    let [eval, prev, best] = energies;
    let o = addr_of!(*output).cast_mut();
    // SAFETY: The tracepoint reads the task and the output during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_compute_energy(
            p,
            eval_cpu,
            eval as c_ulong,
            prev as c_ulong,
            best as c_ulong,
            best_energy_cpu,
            o,
        )
    });
}

/// C `trace_sched_task_util(p, candidates, best_energy_cpu, sync, need_idle, fastpath, start_t,
/// uclamp_boosted, start_cpu, yield_cnt)`.
#[inline(always)]
pub(crate) fn trace_task_util(task: &Task, args: &TaskUtilTrace) {
    let p = task.as_ptr();
    // SAFETY: The tracepoint reads the task and its WALT data during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_task_util(
            p,
            args.candidates,
            args.best_energy_cpu,
            args.sync,
            args.need_idle,
            args.fastpath,
            args.start_t,
            args.uclamp_boosted,
            args.start_cpu,
            args.yield_cnt,
        )
    });
}

/// Picks the CPU of a waking fair task.
#[lunar::hook(android_rvh_select_task_rq_fair)]
fn select_task_rq_fair(
    _data: &(),
    task: &Task,
    prev_cpu: c_int,
    sd_flag: c_int,
    wake_flags: c_int,
    target_cpu: &mut Slot,
) {
    // SAFETY: select_task_rq() calls the hook with the task's pi_lock held and interrupts off,
    // which is an RCU read side.
    let side = unsafe { lb::assume_read_side() };
    crate::cfs::select_task_rq_fair(task, prev_cpu, sd_flag, wake_flags, target_cpu, side);
}

/// Registers the placement hook and the MVP hooks for good, ignoring failures as C did (C
/// `walt_cfs_init()`), from WALT's one-shot initialization.
#[no_mangle]
pub(crate) extern "C" fn walt_cfs_init() {
    static NONE: () = ();
    // SAFETY: WALT's one-shot initializer calls this, and WALT never unloads: the probe and the
    // static data stay. C registered the same probe with NULL data.
    unsafe {
        let _ = register::<select_task_rq_fair::Hook>(&NONE);
    }
    crate::mvp::init();
}

/// C `walt_find_energy_efficient_cpu()`: the CPU for the fair task `p`, or -1 when the root
/// domain has no performance domain. The OEM call route names it, and the scheduler tick's
/// misfit check calls the Rust function directly. A C caller may not hold p->pi_lock, so it
/// asks no placement policy.
///
/// # Safety
/// `p` is a live task; the caller holds the RCU read lock or has interrupts off, as the
/// scheduler's placement hook and the tick do.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_find_energy_efficient_cpu(
    p: *mut task_struct,
    prev_cpu: c_int,
    sync: c_int,
    sibling_count_hint: c_int,
) -> c_int {
    let Some(prev) = Cpu::from_raw(prev_cpu) else {
        return prev_cpu;
    };
    // SAFETY: As the caller guarantees.
    let (task, side) = unsafe { (Task::from_raw(p), lb::assume_read_side()) };
    crate::cfs::find_energy_efficient_cpu(task, prev, sync != 0, sibling_count_hint, false, side)
}

/// The body of C `cpu_util_without(cpu, p)`, which walt_cfs.c defines and exports with the OEM
/// hooks: the export CRC comes from the C definition. 0 for a CPU that is not possible.
///
/// # Safety
/// `p` is a live task.
#[no_mangle]
pub(crate) unsafe extern "C" fn cpu_util_without_rust(cpu: c_int, p: *mut task_struct) -> c_ulong {
    let Some(cpu) = Cpu::from_raw(cpu) else {
        return 0;
    };
    // SAFETY: As the caller guarantees.
    let task = unsafe { Task::from_raw(p) };
    crate::cfs::cpu_util_without(cpu, task) as c_ulong
}

/// C `can_fit_low_prio_task(p, cpu)`, which the fit checks of walt.h call: false for a CPU that
/// is not possible.
///
/// # Safety
/// `p` is a live task.
#[no_mangle]
pub(crate) unsafe extern "C" fn can_fit_low_prio_task(p: *mut task_struct, cpu: c_int) -> bool {
    let Some(cpu) = Cpu::from_raw(cpu) else {
        return false;
    };
    // SAFETY: As the caller guarantees.
    let task = unsafe { Task::from_raw(p) };
    crate::cfs::can_fit_low_prio_task(task, cpu)
}

/// C `walt_cpu_energy(cpu, max_util, sum_util)`, from the pipeline rearrangement.
#[no_mangle]
pub(crate) extern "C" fn walt_cpu_energy(
    cpu: c_int,
    max_util: c_ulong,
    sum_util: c_ulong,
) -> c_ulong {
    crate::cfs::energy::cpu_energy(cpu, max_util as usize, sum_util as usize) as c_ulong
}

/// C `create_freq_to_cost()`, from WALT's topology setup.
#[no_mangle]
pub(crate) extern "C" fn create_freq_to_cost() {
    crate::cfs::energy::create_freq_to_cost();
}

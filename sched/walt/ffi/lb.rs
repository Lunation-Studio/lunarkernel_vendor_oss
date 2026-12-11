// SPDX-License-Identifier: GPL-2.0-only

//! The WALT state of CPUs and tasks that load balancing reads, the plain runqueue locks and the
//! task moves under them, the active balance stopper, the rotation work, the newidle balance
//! lock sequence and the C entry points of the balancer.

use core::{
    marker::PhantomData,
    mem::MaybeUninit,
    ops::Deref,
    ptr::{
        addr_of,
        addr_of_mut,
        null_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicI32,
        AtomicU64,
        AtomicUsize,
        Ordering::{
            Relaxed,
            SeqCst, //
        }, //
    }, //
};
use lunar::{
    bindings::{
        self as b,
        task_struct, //
    },
    cpu::{
        IlbSlot,
        PerCpuValue,
        PossibleCpu, //
    },
    cpumask::{
        self,
        CpuId,
        Cpumask, //
    },
    ffi::{
        c_int,
        c_uint,
        c_ulong,
        c_void, //
    },
    sched::{
        Rq,
        RqLocked, //
    },
    sync::{
        rcu,
        read_once,
        RawSpin,
        RawSpinIrqGuard, //
    },
    task::{
        OnRq,
        Task, //
    },
    vendor_hook::register_restricted as register, //
};

use super::generated as c;
use crate::lb::{
    can_migrate_task,
    new_ilb,
    sched_nohz_balancer_kick, //
};

/// Reads a field of a C object once, as C reads it.
macro_rules! read {
    ($ptr:expr, $($field:tt)+) => {
        addr_of!((*$ptr).$($field)+).read_volatile()
    };
}

const ACTIVE_BALANCE: usize = c::walt_lb_layout_LUNAR_LB_RQ_ACTIVE_BALANCE as usize;
const PUSH_CPU: usize = c::walt_lb_layout_LUNAR_LB_RQ_PUSH_CPU as usize;
const MISFIT_TASK_LOAD: usize = c::walt_lb_layout_LUNAR_LB_RQ_MISFIT_TASK_LOAD as usize;
const CLOCK: usize = c::walt_lb_layout_LUNAR_LB_RQ_CLOCK as usize;
const AVG_IDLE: usize = c::walt_lb_layout_LUNAR_LB_RQ_AVG_IDLE as usize;
const IDLE_STAMP: usize = c::walt_lb_layout_LUNAR_LB_RQ_IDLE_STAMP as usize;
const TTWU_PENDING: usize = c::walt_lb_layout_LUNAR_LB_RQ_TTWU_PENDING as usize;
const NR_IOWAIT: usize = c::walt_lb_layout_LUNAR_LB_RQ_NR_IOWAIT as usize;
const RT_QUEUED: usize = c::walt_lb_layout_LUNAR_LB_RQ_RT_QUEUED as usize;
const PUSHABLE: usize = c::walt_lb_layout_LUNAR_LB_RQ_PUSHABLE as usize;

// The type that each accessor reads has the size of the C field.
const _: () = {
    use core::mem::size_of;

    assert!(c::walt_lb_layout_LUNAR_LB_RQ_ACTIVE_BALANCE_SIZE as usize == size_of::<i32>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_PUSH_CPU_SIZE as usize == size_of::<i32>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_MISFIT_TASK_LOAD_SIZE as usize == size_of::<usize>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_CLOCK_SIZE as usize == size_of::<u64>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_AVG_IDLE_SIZE as usize == size_of::<u64>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_IDLE_STAMP_SIZE as usize == size_of::<u64>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_TTWU_PENDING_SIZE as usize == size_of::<u32>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_NR_IOWAIT_SIZE as usize == size_of::<i32>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_RT_QUEUED_SIZE as usize == size_of::<i32>());
    assert!(c::walt_lb_layout_LUNAR_LB_RQ_PUSHABLE_SIZE as usize == size_of::<b::list_head>());
    // android_task_vendor_data() is the address after the task_struct that C allocates.
    assert!(c::walt_lb_abi_WALT_LB_TASK_SIZE as usize == size_of::<task_struct>());
};

/// C `NOHZ_KICK_MASK`.
pub(crate) const NOHZ_KICK_MASK: c_uint = c::walt_lb_abi_WALT_LB_NOHZ_KICK_MASK as c_uint;

/// C `MIN_UTIL_FOR_STORAGE_BALANCING`.
pub(crate) const STORAGE_UTIL: u16 = c::walt_lb_abi_WALT_LB_STORAGE_UTIL as u16;

/// C `TASK_BOOST_STRICT_MAX`.
pub(crate) const BOOST_STRICT_MAX: c_int = c::task_boost_type_TASK_BOOST_STRICT_MAX as c_int;

/// C `STORAGE_BOOST`.
pub(crate) const STORAGE_BOOST: u32 = c::STORAGE_BOOST;

/// C `WALT_LOW_LATENCY_BIT_MASK`.
const LOW_LATENCY_MASK: u8 = c::walt_lb_abi_WALT_LB_LOW_LATENCY_MASK as u8;

/// C `CPU_RESERVED`, a bit of `walt_rq.walt_flags`.
const RESERVED: usize = 1 << c::walt_lb_abi_WALT_LB_RESERVED_BIT;

/// A possible CPU, as the C balancer indexes its runqueue and WALT state.
#[derive(Clone, Copy)]
pub(crate) struct Cpu {
    cpu: PossibleCpu,
    id: CpuId,
}

impl Cpu {
    pub(crate) fn new(cpu: PossibleCpu) -> Self {
        Self {
            cpu,
            // SAFETY: A possible CPU is below nr_cpu_ids.
            id: unsafe { CpuId::from_u32_unchecked(cpu.id()) },
        }
    }

    /// The CPU of a mask, when it is possible (every mask here is a subset of the possible
    /// mask).
    #[inline(always)]
    pub(crate) fn of(id: CpuId) -> Option<Self> {
        PossibleCpu::new(u32::from(id)).map(Self::new)
    }

    /// The CPU of a C CPU number, when it is a possible CPU.
    #[inline(always)]
    pub(crate) fn from_raw(cpu: c_int) -> Option<Self> {
        u32::try_from(cpu)
            .ok()
            .and_then(PossibleCpu::new)
            .map(Self::new)
    }

    /// The CPU of the runqueue that `task` is on or last ran on (C `task_cpu(p)`).
    #[inline(always)]
    pub(crate) fn of_task(task: &Task) -> Self {
        // SAFETY: set_task_cpu() stores only possible CPUs.
        Self::new(unsafe { PossibleCpu::new_unchecked(task.cpu()) })
    }

    /// The CPU of a runqueue (C `cpu_of(rq)`).
    #[inline(always)]
    pub(crate) fn of_rq(rq: &Rq) -> Self {
        // SAFETY: Every runqueue belongs to a possible CPU.
        Self::new(unsafe { PossibleCpu::new_unchecked(rq.cpu()) })
    }

    #[inline(always)]
    pub(crate) fn raw(self) -> c_int {
        self.cpu.id() as c_int
    }

    #[inline(always)]
    pub(crate) fn id(self) -> CpuId {
        self.id
    }

    #[inline(always)]
    pub(crate) fn possible(self) -> PossibleCpu {
        self.cpu
    }

    /// C `cpu_rq(cpu)`.
    #[inline(always)]
    pub(crate) fn rq(self) -> &'static Rq {
        let rq = self.cpu.offset().ptr(addr_of_mut!(c::runqueues));
        // SAFETY: A possible CPU's runqueue is per-CPU kernel data that is never freed.
        unsafe { Rq::from_raw(rq.cast()) }
    }

    #[inline(always)]
    fn base(self) -> *const u8 {
        self.cpu
            .offset()
            .ptr(addr_of_mut!(c::runqueues))
            .cast_const()
            .cast()
    }

    /// C `&per_cpu(walt_rq, cpu)`.
    #[inline(always)]
    fn wrq(self) -> *mut c::walt_rq {
        self.cpu.offset().ptr(addr_of_mut!(c::walt_rq))
    }

    /// C `cpu_active(cpu)`.
    #[inline(always)]
    pub(crate) fn active(self) -> bool {
        cpumask::active().test(self.id)
    }

    /// C `cpu_online(cpu)`.
    #[inline(always)]
    pub(crate) fn online(self) -> bool {
        cpumask::online().test(self.id)
    }

    /// C `cpu_halted(cpu)`.
    #[inline(always)]
    pub(crate) fn halted(self) -> bool {
        super::halt::halted().test(self.id)
    }

    /// C `cpu_partial_halted(cpu)`.
    #[inline(always)]
    pub(crate) fn partly_halted(self) -> bool {
        super::halt::partly_halted().test(self.id)
    }

    /// C `sched_cpu_high_irqload(cpu)`.
    #[inline(always)]
    pub(crate) fn high_irqload(self) -> bool {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads the flag without a lock.
        let high = unsafe { read!(self.wrq(), high_irqload) };
        high || high_irq_cpus().test(self.id)
    }

    #[inline(always)]
    fn flags(self) -> &'static AtomicUsize {
        // SAFETY: The CPU's WALT runqueue is permanent; C changes walt_flags with atomic bit
        // operations only.
        unsafe { AtomicUsize::from_ptr(addr_of_mut!((*self.wrq()).walt_flags)) }
    }

    /// C `is_reserved(cpu)`.
    #[inline(always)]
    pub(crate) fn reserved(self) -> bool {
        self.flags().load(Relaxed) & RESERVED != 0
    }

    /// C `mark_reserved(cpu)` (`test_and_set_bit()`, fully ordered); the previous bit is not
    /// used.
    #[inline(always)]
    pub(crate) fn mark_reserved(self) {
        self.flags().fetch_or(RESERVED, SeqCst);
    }

    /// C `clear_reserved(cpu)` (`clear_bit()`, unordered).
    #[inline(always)]
    pub(crate) fn clear_reserved(self) {
        self.flags().fetch_and(!RESERVED, Relaxed);
    }

    /// C `cpu_rq(cpu)->active_balance`, read without the lock as C does.
    #[inline(always)]
    pub(crate) fn active_balance(self) -> bool {
        // SAFETY: The runqueue is permanent; Clang located this int (asserted above).
        unsafe { read_once::read_u32::<ACTIVE_BALANCE>(self.base()) != 0 }
    }

    /// C `cpu_rq(cpu)->misfit_task_load`, read without the lock as C does.
    #[inline(always)]
    pub(crate) fn misfit_task_load(self) -> usize {
        // SAFETY: The runqueue is permanent; Clang located this unsigned long.
        unsafe { read_once::read_word::<MISFIT_TASK_LOAD>(self.base()) }
    }

    /// C `cpu_rq(cpu)->clock`, read without the lock as C does: the tick updated it.
    #[inline(always)]
    pub(crate) fn clock(self) -> u64 {
        // SAFETY: The runqueue is permanent; Clang located this u64.
        unsafe { read_once::read_u64::<CLOCK>(self.base()) }
    }

    /// C `has_pushable_tasks(cpu_rq(cpu))`: the realtime pushable list is not empty, read
    /// without the lock as C does.
    #[inline(always)]
    pub(crate) fn has_pushable(self) -> bool {
        // SAFETY: The runqueue is permanent; Clang located the list head. Only its first
        // pointer is read.
        let next = unsafe { read_once::read_word::<PUSHABLE>(self.base()) };
        next != (self.base() as usize).wrapping_add(PUSHABLE)
    }

    /// C `walt_lb_cpu_util(cpu)`: the scaled cumulative runnable average.
    #[inline(always)]
    pub(crate) fn util(self) -> usize {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads it without a lock.
        unsafe { read!(self.wrq(), walt_stats.cumulative_runnable_avg_scaled) as usize }
    }

    /// C `capacity_orig_of(cpu)`.
    #[inline(always)]
    pub(crate) fn capacity_orig(self) -> usize {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads it without a lock.
        unsafe { read!(self.wrq(), cpu_capacity_orig) as usize }
    }

    /// C `cpu_util(cpu)`.
    #[inline(always)]
    pub(crate) fn cpu_util(self) -> usize {
        self.util().min(self.capacity_orig())
    }

    /// C `per_cpu(walt_rq, cpu).walt_stats.nr_big_tasks`.
    #[inline(always)]
    pub(crate) fn nr_big_tasks(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads it without a lock.
        unsafe { read!(self.wrq(), walt_stats.nr_big_tasks) }
    }

    #[inline(always)]
    fn cluster(self) -> *mut c::walt_sched_cluster {
        // SAFETY: The CPU's WALT runqueue is permanent; WALT publishes the cluster before it
        // registers the balancer.
        unsafe { read!(self.wrq(), cluster) }
    }

    /// C `cpu_cluster(cpu)->id`.
    #[inline(always)]
    pub(crate) fn cluster_id(self) -> c_int {
        // SAFETY: Clusters are permanent once WALT has published them.
        unsafe { read!(self.cluster(), id) }
    }

    /// C `same_cluster(cpu, other)` (`cpu_cluster(cpu) == cpu_cluster(other)`).
    #[inline(always)]
    pub(crate) fn same_cluster(self, other: Cpu) -> bool {
        self.cluster() == other.cluster()
    }

    /// C `is_min_possible_cluster_cpu(cpu)`.
    #[inline(always)]
    pub(crate) fn min_cluster(self) -> bool {
        // SAFETY: A permanent int that the topology setup writes once.
        let min = unsafe { read_once::read_u32::<0>(addr_of!(c::min_possible_cluster_id).cast()) };
        self.cluster_id() == min as c_int
    }

    /// C `cpu_overutilized(cpu)`, in C's unsigned long arithmetic.
    #[inline(always)]
    pub(crate) fn overutilized(self) -> bool {
        let id = self.cluster_id() as usize;
        // SAFETY: The cluster id indexes the permanent margin table as in C, which reads it
        // without a lock.
        let margin = unsafe {
            addr_of!(c::sched_capacity_margin_up)
                .cast::<c_uint>()
                .add(id)
                .read_volatile()
        };
        self.capacity_orig().wrapping_mul(1024) < self.cpu_util().wrapping_mul(margin as usize)
    }

    /// C `ASYMCAP_BOOST(cpu)`.
    #[inline(always)]
    pub(crate) fn asymcap_boost(self) -> bool {
        let boost = addr_of!(c::sysctl_sched_asymcap_boost).cast();
        // SAFETY: The sysctl storage is a permanent unsigned int.
        let boost = unsafe { read_once::read_u32::<0>(boost) };
        boost != 0 && !self.min_cluster() && !self.partly_halted()
    }

    /// C `available_idle_cpu(cpu)`.
    #[inline(always)]
    pub(crate) fn idle(self) -> bool {
        // SAFETY: The function reads the runqueue of a possible CPU.
        unsafe { c::available_idle_cpu(self.raw()) != 0 }
    }

    /// C `cpu_rq(cpu)->curr`, read without the lock as C does.
    pub(crate) fn curr<'a>(self, _rcu: ReadSide<'a>) -> Option<&'a Task> {
        let curr = NonNull::new(self.rq().curr_ptr())?;
        // SAFETY: The read side keeps the task allocated: a task_struct is freed only after a
        // grace period once it can no longer be a runqueue's curr.
        Some(unsafe { Task::from_raw(curr.as_ptr()) })
    }

    /// Whether `task` is this CPU's `push_task` (C `wrq->push_task == p`).
    #[inline(always)]
    pub(crate) fn pushes(self, task: &Task) -> bool {
        // SAFETY: The CPU's WALT runqueue is permanent; only the pointer value is compared.
        unsafe { read!(self.wrq(), push_task) == task.as_ptr() }
    }

    /// C `stop_one_cpu_nowait(cpu, stop_walt_lb_active_migration, cpu_rq(cpu),
    /// &cpu_rq(cpu)->active_balance_work)`.
    fn stop(self) -> bool {
        // SAFETY: The runqueue and its work buffer are permanent; the stopper takes the task
        // reference of push_task.
        unsafe { c::walt_lb_stop(self.raw()) }
    }

    /// C `wake_up_if_idle(cpu)`; called with no runqueue lock held.
    pub(crate) fn wake_if_idle(self) {
        // SAFETY: The function takes the CPU's runqueue lock itself; the caller holds none.
        unsafe { c::wake_up_if_idle(self.raw()) };
    }

    /// C `walt_kick_cpu(cpu)`.
    pub(crate) fn kick(self) {
        // SAFETY: The function sends a reschedule IPI to a possible CPU without sleeping.
        unsafe { c::walt_kick_cpu(self.raw()) };
    }

    /// C `trace_walt_lb_cpu_util(cpu, &per_cpu(walt_rq, cpu))`.
    #[inline(always)]
    pub(crate) fn trace_util(self) {
        // SAFETY: The tracepoint reads the permanent runqueues of a possible CPU.
        lunar::c_trace!(unsafe { c::rust_do_trace_walt_lb_cpu_util(self.raw(), self.wrq()) });
    }

    /// Takes the runqueue lock with interrupts saved (C `raw_spin_lock_irqsave(&rq->__lock,
    /// flags)`); dropping the guard releases it (`raw_spin_unlock_irqrestore()`).
    pub(crate) fn lock(self) -> Locked {
        let rq = self.rq();
        // SAFETY: The runqueue is permanent; the caller holds no runqueue lock.
        let flags = unsafe { c::walt_lb_lock_irqsave(rq.as_ptr().cast()) };
        Locked {
            cpu: self,
            // SAFETY: The lock is held until the guard drops.
            rq: unsafe { RqLocked::from_raw(rq.as_ptr()) },
            flags,
            _not_send: PhantomData,
        }
    }

    /// Takes the runqueue lock while interrupts are off (C `raw_spin_lock(&rq->__lock)`);
    /// dropping the guard releases it (`raw_spin_unlock()`).
    pub(crate) fn lock_raw<'g>(self, _irqs_off: &'g Migration<'_>) -> RawLocked<'g> {
        let rq = self.rq();
        // SAFETY: The runqueue is permanent; interrupts are off and the caller holds no
        // runqueue lock.
        unsafe { c::walt_lb_raw_lock(rq.as_ptr().cast()) };
        RawLocked {
            cpu: self,
            // SAFETY: The lock is held until the guard drops.
            rq: unsafe { RqLocked::from_raw(rq.as_ptr()) },
            _irqs_off: PhantomData,
        }
    }

    /// C `is_max_possible_cluster_cpu(cpu)`.
    #[inline(always)]
    pub(crate) fn max_cluster(self) -> bool {
        // SAFETY: A permanent int that the topology setup writes once.
        let max = unsafe { read_once::read_u32::<0>(addr_of!(c::max_possible_cluster_id).cast()) };
        self.cluster_id() == max as c_int
    }

    /// C `__cpu_overutilized(cpu, delta)`, in C's unsigned long arithmetic.
    #[inline(always)]
    pub(crate) fn overutilized_by(self, delta: c_int) -> bool {
        super::rt::Cpu::of(self.cpu).overutilized(delta)
    }

    /// C `sched_cpu_high_irqload(cpu)`, with the storage interrupt mask read as one word for the
    /// loops over CPUs.
    #[inline(always)]
    pub(crate) fn high_irq(self) -> bool {
        super::rt::Cpu::of(self.cpu).high_irqload()
    }

    /// C `per_cpu(walt_rq, cpu).num_mvp_tasks`, read without the lock as C does.
    #[inline(always)]
    pub(crate) fn mvp_tasks(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads it without a lock.
        unsafe { read!(self.wrq(), num_mvp_tasks) }
    }

    /// C `wrq->prev_runnable_sum + wrq->grp_time.prev_runnable_sum`, read without the lock as C
    /// does.
    #[inline(always)]
    pub(crate) fn prs(self) -> u64 {
        // SAFETY: The CPU's WALT runqueue is permanent; C reads both sums without a lock.
        let (prs, grp) = unsafe {
            (
                read!(self.wrq(), prev_runnable_sum),
                read!(self.wrq(), grp_time.prev_runnable_sum),
            )
        };
        prs.wrapping_add(grp)
    }

    /// C `walt_nr_rtg_high_prio(cpu)`.
    #[inline(always)]
    pub(crate) fn nr_rtg_high_prio(self) -> c_uint {
        super::rt::Cpu::of(self.cpu).nr_rtg_high_prio()
    }

    /// C `walt_get_idle_exit_latency(cpu_rq(cpu))`: 0 when the CPU is not idle.
    #[inline(always)]
    pub(crate) fn idle_exit_latency(self, rcu: &rcu::Guard) -> c_uint {
        super::rt::Cpu::of(self.cpu).idle_exit_latency(rcu)
    }

    /// C `cpu_util_cum(cpu)`.
    #[inline(always)]
    pub(crate) fn util_cum(self) -> usize {
        super::rt::Cpu::of(self.cpu).util_cum()
    }

    /// C `cpu_cluster(cpu)->sibling_cluster`, -1 for none.
    #[inline(always)]
    pub(crate) fn sibling_cluster(self) -> c_int {
        // SAFETY: Clusters are permanent once WALT has published them.
        c_int::from(unsafe { read!(self.cluster(), sibling_cluster) })
    }

    /// C `cpu_cluster(cpu)->max_possible_freq`.
    #[inline(always)]
    pub(crate) fn max_possible_freq(self) -> c_uint {
        // SAFETY: Clusters are permanent once WALT has published them.
        unsafe { read!(self.cluster(), max_possible_freq) }
    }

    /// C `cpu_cluster(cpu)->freq_to_cost[index]`; panics past the table, where C's bounds check
    /// traps.
    #[inline(always)]
    pub(crate) fn freq_to_cost(self, index: usize) -> c_uint {
        // SAFETY: Clusters are permanent once WALT has published them; the index is checked
        // against the array.
        unsafe { addr_of!((*self.cluster()).freq_to_cost[index]).read_volatile() }
    }

    /// C `cpu_cluster(cpu)->freq_to_cost[index] = cost`; panics past the table, where C's
    /// bounds check traps.
    pub(crate) fn set_freq_to_cost(self, index: usize, cost: c_uint) {
        // SAFETY: Clusters are permanent once WALT has published them; WALT's topology setup
        // writes the table, which placement reads as plain scalars. The index is checked
        // against the array.
        unsafe { addr_of_mut!((*self.cluster()).freq_to_cost[index]).write_volatile(cost) };
    }

    /// C `arch_scale_cpu_capacity(cpu)` (`per_cpu(cpu_scale, cpu)`).
    #[inline(always)]
    pub(crate) fn scale_cpu(self) -> usize {
        // SAFETY: The arm64 topology's per-CPU capacity of a possible CPU is permanent.
        unsafe {
            self.cpu
                .offset()
                .ptr(addr_of_mut!(b::cpu_scale))
                .read_volatile() as usize
        }
    }

    /// C `arch_scale_freq_capacity(cpu)` (`per_cpu(arch_freq_scale, cpu)`).
    #[inline(always)]
    pub(crate) fn freq_scale(self) -> usize {
        // SAFETY: The arm64 topology's per-CPU frequency scale of a possible CPU is permanent.
        unsafe {
            self.cpu
                .offset()
                .ptr(addr_of_mut!(b::arch_freq_scale))
                .read_volatile() as usize
        }
    }

    /// C `trace_sched_cpu_util(cpu, NULL)`.
    #[inline(always)]
    pub(crate) fn trace_cpu_util(self) {
        // SAFETY: The tracepoint reads the permanent state of a possible CPU; it takes NULL for
        // no mask.
        lunar::c_trace!(unsafe { c::rust_do_trace_sched_cpu_util(self.raw(), null_mut()) });
    }
}

/// Proof that the code reads under the RCU read side, so that a runqueue's current task read
/// without the lock stays allocated: interrupts are off, or the C caller holds the RCU read
/// lock.
#[derive(Clone, Copy)]
pub(crate) struct ReadSide<'a>(PhantomData<&'a *mut ()>);

/// `walt_lb_migration_lock`, taken with interrupts saved; it also proves that interrupts are
/// off.
#[must_use = "dropping the guard releases the lock at once"]
pub(crate) struct Migration<'a> {
    _lock: RawSpinIrqGuard<'a, ()>,
}

impl Migration<'_> {
    /// C `raw_spin_lock_irqsave(&walt_lb_migration_lock, flags)`; dropping the guard releases
    /// it.
    pub(crate) fn lock() -> Migration<'static> {
        Migration {
            _lock: MIGRATION.lock_irqsave(),
        }
    }

    pub(crate) fn read_side(&self) -> ReadSide<'_> {
        ReadSide(PhantomData)
    }
}

/// A runqueue lock taken by [`Cpu::lock`]; dereferences to the locked runqueue.
#[must_use = "dropping the guard releases the lock at once"]
pub(crate) struct Locked {
    cpu: Cpu,
    rq: &'static RqLocked,
    flags: c_ulong,
    _not_send: PhantomData<*mut ()>,
}

impl Locked {
    /// Picks a task to move to `dst` (C `move_task()` from the busy test to the selection):
    /// `choose` sees the fair tasks of this runqueue's CFS list, from the back, that are not
    /// delayed and may run on `dst`, and returns one of them. Gives the guard back when the
    /// runqueue is already balancing, `dst` is this CPU or not active, or `choose` returns none.
    pub(crate) fn pick(
        self,
        dst: Cpu,
        choose: impl for<'r, 'i> FnOnce(
            &'i mut (dyn Iterator<Item = Candidate<'r>> + 'i),
        ) -> Option<Candidate<'r>>,
    ) -> Result<Picked, Self> {
        if active_balance(self.rq) || dst.id() == self.cpu.id() || !dst.active() {
            return Err(self);
        }
        self.select(dst, |tasks| {
            let mut candidates =
                tasks.filter(|task| !delayed(task) && fair(task) && task.cpus_ptr().test(dst.id()));
            choose(&mut candidates)
        })
    }

    /// Picks a task to move to `dst`: `choose` sees every task of this runqueue's CFS list,
    /// from the back (C `list_for_each_entry_reverse(p, &rq->cfs_tasks, se.group_node)`), and
    /// returns one of them. Gives the guard back when `dst` is this CPU or `choose` returns
    /// none.
    pub(crate) fn select(
        self,
        dst: Cpu,
        choose: impl for<'r, 'i> FnOnce(
            &'i mut (dyn Iterator<Item = Candidate<'r>> + 'i),
        ) -> Option<Candidate<'r>>,
    ) -> Result<Picked, Self> {
        if dst.id() == self.cpu.id() {
            return Err(self);
        }
        let mut candidates = self.rq.cfs_tasks().rev().map(|task| Candidate {
            task,
            _rq: PhantomData,
        });
        let Some(Candidate { task, .. }) = choose(&mut candidates) else {
            return Err(self);
        };
        Ok(Picked {
            task: NonNull::from(task).cast(),
            dst,
            rq: self,
        })
    }

    /// Hands the running task of this runqueue to the stopper for `dst` (C `rq->active_balance
    /// = 1; rq->push_cpu = dst_cpu; get_task_struct(p); wrq->push_task = p;`); gives the guard
    /// back unchanged while the runqueue is already balancing.
    pub(crate) fn push_curr(self, dst: Cpu) -> Result<(Locked, Push), Locked> {
        if active_balance(self.rq) {
            return Err(self);
        }
        let task = self.rq.curr();
        // SAFETY: The lock is held, the task runs on this runqueue and none is pushed.
        let push = unsafe { push(self.rq, self.cpu, task, dst) };
        Ok((self, push))
    }
}

impl Deref for Locked {
    type Target = RqLocked;

    fn deref(&self) -> &RqLocked {
        self.rq
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: The guard took this lock with these saved flags on this task.
        unsafe { c::walt_lb_unlock_irqrestore(self.rq.as_ptr().cast(), self.flags) };
    }
}

/// A runqueue lock taken by [`Cpu::lock_raw`] while interrupts are off.
#[must_use = "dropping the guard releases the lock at once"]
pub(crate) struct RawLocked<'g> {
    cpu: Cpu,
    rq: &'static RqLocked,
    _irqs_off: PhantomData<&'g *mut ()>,
}

impl RawLocked<'_> {
    /// As [`Locked::push_curr`].
    pub(crate) fn push_curr(self, dst: Cpu) -> Result<(Self, Push), Self> {
        if active_balance(self.rq) {
            return Err(self);
        }
        let task = self.rq.curr();
        // SAFETY: The lock is held, the task runs on this runqueue and none is pushed.
        let push = unsafe { push(self.rq, self.cpu, task, dst) };
        Ok((self, push))
    }
}

impl Deref for RawLocked<'_> {
    type Target = RqLocked;

    fn deref(&self) -> &RqLocked {
        self.rq
    }
}

impl Drop for RawLocked<'_> {
    fn drop(&mut self) {
        // SAFETY: The guard took this lock on this task.
        unsafe { c::walt_lb_raw_unlock(self.rq.as_ptr().cast()) };
    }
}

/// A task of the locked runqueue's CFS list; it exists only inside the `choose` callback of
/// [`Locked::pick`] and [`Locked::select`].
#[derive(Clone, Copy)]
pub(crate) struct Candidate<'r> {
    task: &'r Task,
    _rq: PhantomData<fn(&'r ()) -> &'r ()>,
}

impl Deref for Candidate<'_> {
    type Target = Task;

    fn deref(&self) -> &Task {
        self.task
    }
}

/// A task queued on a locked runqueue, chosen for its destination. It holds the lock, so the
/// task stays queued there until it is pushed or moved, or the lock is dropped with it.
#[must_use = "dropping the task releases the runqueue lock at once"]
pub(crate) struct Picked {
    task: NonNull<task_struct>,
    dst: Cpu,
    rq: Locked,
}

impl Picked {
    /// Splits by whether the task runs on its CPU now (C `task_on_cpu(rq, p)`), which decides
    /// how it can move.
    pub(crate) fn state(self) -> State {
        // SAFETY: The task is queued on this runqueue, whose lock the guard holds.
        if unsafe { on_cpu(self.task.as_ptr()) } {
            State::Running(Running(self))
        } else {
            State::Queued(Queued(self))
        }
    }
}

/// A picked task, by whether it runs.
pub(crate) enum State {
    Running(Running),
    Queued(Queued),
}

/// A picked task that runs on its CPU; only the stopper can move it.
#[must_use = "dropping the task releases the runqueue lock at once"]
pub(crate) struct Running(Picked);

impl Running {
    /// C `rq->active_balance = 1; rq->push_cpu = dst_cpu; get_task_struct(p); wrq->push_task
    /// = p;` under the lock; gives back the guard, whose runqueue is then busy. Gives the
    /// guard back unchanged while the runqueue is already balancing (C checks that before it
    /// picks the task).
    pub(crate) fn push(self) -> Result<(Locked, Push), Locked> {
        let Self(Picked { task, dst, rq }) = self;
        if active_balance(rq.rq) {
            return Err(rq);
        }
        // SAFETY: The guard holds the lock and keeps the task queued on its runqueue.
        let task = unsafe { Task::from_raw(task.as_ptr()) };
        // SAFETY: As above, and the runqueue is not balancing.
        let push = unsafe { push(rq.rq, rq.cpu, task, dst) };
        Ok((rq, push))
    }
}

/// A picked task that is queued but does not run.
#[must_use = "dropping the task releases the runqueue lock at once"]
pub(crate) struct Queued(Picked);

impl Queued {
    /// Moves the task to its destination (C `walt_detach_task(p, src_rq, dst_rq)`, unlock
    /// this runqueue, lock `dst`'s, `walt_attach_task(p, dst_rq)`, unlock).
    pub(crate) fn move_to(self) -> Traced {
        let Self(Picked { task, dst, rq }) = self;
        let dst_rq = dst.rq().as_ptr().cast();
        // SAFETY: The task is queued on this runqueue, whose lock the guard holds, and does
        // not run; the destination runqueue is permanent.
        unsafe { detach(task.as_ptr(), rq.rq.as_ptr().cast(), dst_rq) };
        drop(rq);
        let dst_rq = dst.lock();
        // SAFETY: A detached task is migrating: it cannot run or exit until it is attached,
        // and the destination lock is held.
        unsafe { attach(task.as_ptr(), dst_rq.rq.as_ptr().cast()) };
        Traced(task)
    }
}

/// A task handed to the stopper of its CPU, with the reference that `push_task` holds.
#[must_use = "a pushed runqueue stays balancing until its stopper runs"]
pub(crate) struct Push {
    task: NonNull<task_struct>,
    cpu: Cpu,
}

impl Push {
    /// C `trace_walt_active_load_balance(p, src_cpu, dst_cpu, wts)`.
    pub(crate) fn trace(&self, src: Cpu, dst: Cpu) {
        let p = self.task.as_ptr();
        // SAFETY: push_task holds a reference to the task until the stopper, which is not
        // queued yet, drops it.
        lunar::c_trace!(unsafe {
            c::rust_do_trace_walt_active_load_balance(p, src.raw(), dst.raw(), wts(p))
        });
    }

    /// Queues the stopper of the CPU whose runqueue was pushed, which takes the task
    /// reference; the caller dropped that runqueue's lock first. As in C, a refused stopper
    /// leaves the runqueue balancing and the reference in `push_task`.
    pub(crate) fn stop(self) -> bool {
        self.cpu.stop()
    }
}

/// A task pointer that only trace events read (C passes `p` to the tracepoint, which reads
/// `p->pid`).
#[derive(Clone, Copy)]
pub(crate) struct Traced(NonNull<task_struct>);

impl Traced {
    pub(crate) fn new(task: &Task) -> Self {
        Self(NonNull::from(task).cast())
    }
}

/// The runqueue lock that the scheduler holds and pinned around `android_rvh_sched_newidle_balance`
/// (C `this_rq` and `rf`), locked and pinned. Newidle balance hands it back, which proves
/// that every path relocks and repins the runqueue before C continues.
#[must_use = "the scheduler expects the runqueue locked and pinned"]
pub(crate) struct Pinned<'a> {
    rq: &'a RqLocked,
    rf: *mut b::rq_flags,
}

impl<'a> Pinned<'a> {
    pub(crate) fn rq(&self) -> &RqLocked {
        self.rq
    }

    /// C `rq_unpin_lock(this_rq, rf)`.
    pub(crate) fn unpin(self) -> Unpinned<'a> {
        // SAFETY: The lock is held and pinned with rf.
        unsafe { c::walt_lb_unpin(self.rq.as_ptr().cast(), self.rf.cast()) };
        Unpinned {
            rq: self.rq,
            rf: self.rf,
        }
    }
}

/// The newidle runqueue, locked and unpinned.
#[must_use = "the runqueue must be repinned before the scheduler continues"]
pub(crate) struct Unpinned<'a> {
    rq: &'a RqLocked,
    rf: *mut b::rq_flags,
}

impl<'a> Unpinned<'a> {
    pub(crate) fn rq(&self) -> &RqLocked {
        self.rq
    }

    /// C `rq_repin_lock(this_rq, rf)`.
    pub(crate) fn repin(self) -> Pinned<'a> {
        // SAFETY: The lock is held and was unpinned from rf.
        unsafe { c::walt_lb_repin(self.rq.as_ptr().cast(), self.rf.cast()) };
        Pinned {
            rq: self.rq,
            rf: self.rf,
        }
    }

    /// C `raw_spin_unlock(&this_rq->__lock)`: nothing reaches the runqueue as locked until
    /// [`Unlocked::lock`].
    pub(crate) fn unlock(self) -> Unlocked<'a> {
        // SAFETY: The lock is held and unpinned; interrupts stay off.
        unsafe { c::walt_lb_raw_unlock(self.rq.as_ptr().cast()) };
        Unlocked {
            rq: self.rq,
            rf: self.rf,
        }
    }

    /// C `double_lock_balance(this_rq, src_rq)`, which may drop and retake this lock; the
    /// guard drops `src`'s lock (`double_unlock_balance()`).
    pub(crate) fn lock_balance(&mut self, src: Cpu) -> Balance<'_, 'a> {
        let src_rq = src.rq();
        // SAFETY: This lock is held and unpinned, interrupts are off, and src's runqueue is
        // another one (the caller compared the CPUs).
        unsafe { c::walt_lb_double_lock_balance(self.rq.as_ptr().cast(), src_rq.as_ptr().cast()) };
        Balance {
            this: self,
            // SAFETY: The lock is held until the guard drops.
            src: unsafe { RqLocked::from_raw(src_rq.as_ptr()) },
            src_cpu: src,
        }
    }
}

/// The newidle runqueue, unlocked and unpinned; interrupts stay off.
#[must_use = "the runqueue must be relocked and repinned before the scheduler continues"]
pub(crate) struct Unlocked<'a> {
    rq: &'a RqLocked,
    rf: *mut b::rq_flags,
}

impl<'a> Unlocked<'a> {
    /// The runqueue, for the snapshot reads that C does without the lock.
    pub(crate) fn rq(&self) -> &Rq {
        self.rq
    }

    /// Interrupts stay off while the lock is dropped.
    pub(crate) fn read_side(&self) -> ReadSide<'_> {
        ReadSide(PhantomData)
    }

    /// C `raw_spin_lock(&this_rq->__lock)`.
    pub(crate) fn lock(self) -> Unpinned<'a> {
        // SAFETY: Interrupts are off and the task holds no runqueue lock.
        unsafe { c::walt_lb_raw_lock(self.rq.as_ptr().cast()) };
        Unpinned {
            rq: self.rq,
            rf: self.rf,
        }
    }
}

/// The source runqueue of a realtime pull, locked by [`Unpinned::lock_balance`] together with
/// the newidle runqueue.
pub(crate) struct Balance<'u, 'a> {
    this: &'u mut Unpinned<'a>,
    src: &'u RqLocked,
    src_cpu: Cpu,
}

impl Balance<'_, '_> {
    pub(crate) fn this(&self) -> &RqLocked {
        self.this.rq
    }

    /// Takes the source's highest pushable realtime task that may run on this CPU (C
    /// `pick_highest_pushable_task(src_rq, this_cpu)`), asks `decide` and moves it here when
    /// it agrees (C `deactivate_task(src_rq, p, 0); set_task_cpu(p, this_cpu);
    /// activate_task(this_rq, p, 0);`); then drops the source lock.
    pub(crate) fn pull(self, decide: impl FnOnce(&Task, &RqLocked) -> bool) -> bool {
        let this = self.this.rq.as_ptr().cast();
        let src = self.src.as_ptr().cast();
        let this_cpu = Cpu::of_rq(self.this.rq).raw();
        // SAFETY: Both locks are held; the function returns a task queued on src that does
        // not run, or NULL.
        let p = unsafe { c::pick_highest_pushable_task(src, this_cpu) };
        let Some(p) = NonNull::new(p) else {
            return false;
        };
        // SAFETY: The source lock keeps the queued task.
        if !decide(unsafe { Task::from_raw(p.as_ptr()) }, self.this.rq) {
            return false;
        }
        // SAFETY: The task is queued on src and does not run; both locks are held.
        unsafe {
            c::deactivate_task(src, p.as_ptr(), 0);
            c::set_task_cpu(p.as_ptr(), this_cpu as c_uint);
            c::activate_task(this, p.as_ptr(), 0);
        }
        true
    }

    /// The CPU of the source runqueue.
    pub(crate) fn src_cpu(&self) -> Cpu {
        self.src_cpu
    }
}

impl Drop for Balance<'_, '_> {
    fn drop(&mut self) {
        // SAFETY: double_lock_balance() took the source lock, which this releases.
        unsafe {
            c::walt_lb_double_unlock_balance(self.this.rq.as_ptr().cast(), self.src.as_ptr().cast())
        };
    }
}

/// The two runqueues of a rotation, locked by [`DoubleLocked::lock`] while interrupts are off.
#[must_use = "dropping the guard releases the locks at once"]
pub(crate) struct DoubleLocked<'g> {
    src: Cpu,
    dst: Cpu,
    _irqs_off: PhantomData<&'g *mut ()>,
}

impl<'g> DoubleLocked<'g> {
    /// C `double_rq_lock(src_rq, dst_rq)` with interrupts off; dropping the guard unlocks both
    /// (`double_rq_unlock()`).
    pub(crate) fn lock(src: Cpu, dst: Cpu, _irqs_off: &'g Migration<'_>) -> Self {
        // SAFETY: Both runqueues are permanent; interrupts are off and no runqueue lock is
        // held.
        unsafe { c::double_rq_lock(src.rq().as_ptr().cast(), dst.rq().as_ptr().cast()) };
        Self {
            src,
            dst,
            _irqs_off: PhantomData,
        }
    }

    pub(crate) fn src(&self) -> &RqLocked {
        // SAFETY: The guard holds the lock.
        unsafe { RqLocked::from_raw(self.src.rq().as_ptr()) }
    }

    pub(crate) fn dst(&self) -> &RqLocked {
        // SAFETY: The guard holds the lock.
        unsafe { RqLocked::from_raw(self.dst.rq().as_ptr()) }
    }

    /// Starts swapping the running tasks of both runqueues (C `walt_lb_check_for_rotation()`
    /// from `get_task_struct()` to `double_rq_unlock()`): references to both tasks, both CPUs
    /// reserved and balancing, and the source CPU's rotation work set up; unlocks. Gives the
    /// guard back while either runqueue is balancing or both are the same.
    pub(crate) fn rotate(self) -> Result<Rotation, Self> {
        if self.src.id() == self.dst.id()
            || active_balance(self.src())
            || active_balance(self.dst())
        {
            return Err(self);
        }
        let src_task = self.src().curr().as_ptr();
        let dst_task = self.dst().curr().as_ptr();
        let work = ROTATE_WORKS.slot(self.src.cpu.offset());
        // SAFETY: Both locks are held and keep both running tasks; the source CPU's work is
        // idle, because only a rotation that set both runqueues balancing queues it and its
        // function clears them only after it is done with the fields.
        unsafe {
            c::walt_lb_get_task(src_task);
            c::walt_lb_get_task(dst_task);
            self.src.mark_reserved();
            self.dst.mark_reserved();
            (*work).src_task = src_task;
            (*work).dst_task = dst_task;
            (*work).src_cpu = self.src.raw();
            (*work).dst_cpu = self.dst.raw();
            set_active_balance(self.dst().as_ptr(), 1);
            set_active_balance(self.src().as_ptr(), 1);
        }
        let src = self.src;
        drop(self);
        Ok(Rotation { src })
    }
}

impl Drop for DoubleLocked<'_> {
    fn drop(&mut self) {
        // SAFETY: The guard took both locks.
        unsafe {
            c::walt_lb_double_unlock(self.src.rq().as_ptr().cast(), self.dst.rq().as_ptr().cast())
        };
    }
}

/// A rotation set up by [`DoubleLocked::rotate`], whose work is not queued yet.
pub(crate) struct Rotation {
    src: Cpu,
}

impl Rotation {
    /// C `queue_work_on(src_cpu, system_highpri_wq, &wr->w)`.
    pub(crate) fn queue(self) {
        let work = ROTATE_WORKS.slot(self.src.cpu.offset());
        // SAFETY: The work was initialized by walt_lb_init() and set up by the rotation.
        unsafe { c::walt_lb_queue_rotate_work(self.src.raw(), addr_of_mut!((*work).w)) };
    }
}

/// The task that the scheduler tick interrupted on this CPU (C `walt_lb_tick()`'s `rq` and
/// `rq->curr`), which cannot change or exit during the tick.
pub(crate) struct Tick<'a> {
    cpu: Cpu,
    rq: &'a Rq,
    curr: &'a Task,
}

impl Tick<'_> {
    pub(crate) fn cpu(&self) -> Cpu {
        self.cpu
    }

    pub(crate) fn rq(&self) -> &Rq {
        self.rq
    }

    pub(crate) fn curr(&self) -> &Task {
        self.curr
    }
}

/// C `struct walt_lb_rotate_work`.
#[repr(C)]
struct RotateWork {
    w: b::work_struct,
    src_task: *mut task_struct,
    dst_task: *mut task_struct,
    src_cpu: c_int,
    dst_cpu: c_int,
}

// SAFETY: The work moves between CPUs as C's per-CPU work did; its fields are written under
// both runqueue locks before it is queued and read by its function after.
unsafe impl Send for RotateWork {}

/// C `call_single_data_t`.
struct Csd(MaybeUninit<b::call_single_data_t>);

// SAFETY: C owns the csd once walt_lb_init() has initialized it.
unsafe impl Send for Csd {}

/// C `walt_lb_migration_lock`.
static MIGRATION: RawSpin<()> = RawSpin::new(c"walt_lb_migration_lock", ());

/// C `DEFINE_PER_CPU(struct walt_lb_rotate_work, walt_lb_rotate_works)`.
#[link_section = ".data..percpu"]
static ROTATE_WORKS: PerCpuValue<RotateWork> = PerCpuValue::new(RotateWork {
    // SAFETY: An all-zero work is valid storage; walt_lb_init() initializes it.
    w: unsafe { MaybeUninit::zeroed().assume_init() },
    src_task: null_mut(),
    dst_task: null_mut(),
    src_cpu: 0,
    dst_cpu: 0,
});

/// C `static DEFINE_PER_CPU(call_single_data_t, nib_csd)`.
#[link_section = ".data..percpu"]
static NIB_CSD: PerCpuValue<Csd> = PerCpuValue::new(Csd(MaybeUninit::zeroed()));

/// C `u64 oscillate_ts_ns`: when the last oscillation started; walt.c reads it.
#[no_mangle]
#[link_section = ".bss"]
static mut oscillate_ts_ns: u64 = 0;

/// C `__read_mostly unsigned int sysctl_sched_force_lb_enable = 1`.
#[no_mangle]
#[link_section = ".data..read_mostly"]
pub(crate) static mut sysctl_sched_force_lb_enable: u32 = 1;

/// The storage interrupt CPUs (C `walt_enforce_high_irq_cpu_mask`).
pub(crate) fn high_irq_cpus() -> &'static Cpumask {
    // SAFETY: The C mask is permanent; `Cpumask` is opaque, so racing C updates are allowed.
    unsafe { Cpumask::as_ref(addr_of!(c::walt_enforce_high_irq_cpu_mask)) }
}

/// The CPUs that storage tasks may move to (C `storage_boost_cpus`).
pub(crate) fn storage_boost_cpus() -> &'static Cpumask {
    // SAFETY: The C mask is permanent; `Cpumask` is opaque, so racing C updates are allowed.
    unsafe { Cpumask::as_ref(addr_of!(c::storage_boost_cpus)) }
}

/// C `num_sched_clusters`.
pub(crate) fn clusters() -> c_int {
    // SAFETY: A permanent int that the topology setup writes.
    unsafe { read_once::read_u32::<0>(addr_of!(c::num_sched_clusters).cast()) as c_int }
}

/// C `&cpu_array[order][index]`; both are below `num_sched_clusters`.
pub(crate) fn cpu_array(order: usize, index: usize) -> &'static Cpumask {
    // SAFETY: WALT builds cpu_array before it registers the balancer and never frees it; the
    // caller keeps both indexes below num_sched_clusters, as C does.
    unsafe {
        let rows = addr_of!(c::cpu_array).read();
        let row = rows.add(order).read();
        Cpumask::as_ref(row.add(index).cast())
    }
}

/// C `walt_rotation_enabled`.
pub(crate) fn rotation_enabled() -> bool {
    // SAFETY: A permanent C bool that WALT writes as one byte.
    unsafe { read_once::read_u8::<0>(addr_of!(c::walt_rotation_enabled).cast()) != 0 }
}

/// C `sysctl_sched_force_lb_enable`.
pub(crate) fn force_lb_enabled() -> bool {
    // SAFETY: A permanent unsigned int that the sysctl writes as one scalar.
    unsafe { read_once::read_u32::<0>(addr_of!(sysctl_sched_force_lb_enable).cast()) != 0 }
}

/// C `oscillate_cpu = cpu` (walt.c's int).
pub(crate) fn set_oscillate_cpu(cpu: c_int) {
    // SAFETY: A permanent aligned int that C reads as one scalar.
    unsafe { AtomicI32::from_ptr(addr_of_mut!(c::oscillate_cpu)) }.store(cpu, Relaxed);
}

/// C `oscillate_ts_ns = per_cpu(cpu_irqtime, raw_smp_processor_id()).irq_start_time`.
pub(crate) fn stamp_oscillation() {
    // SAFETY: The helper reads this CPU's irqtime.
    let start = unsafe { c::walt_lb_irq_start_time() };
    // SAFETY: A permanent aligned u64 that walt.c reads as one scalar.
    unsafe { AtomicU64::from_ptr(addr_of_mut!(oscillate_ts_ns)) }.store(start, Relaxed);
}

/// C `should_oscillate(busy_cpu, &no_oscillate_reason)`.
pub(crate) fn should_oscillate(busy_cpu: c_uint, reason: &mut c_int) -> bool {
    // SAFETY: walt.c checks the CPU number itself; the reason is a live int.
    unsafe { c::should_oscillate(busy_cpu, reason) }
}

/// C `walt_find_energy_efficient_cpu(p, prev_cpu, 0, 1)`, under the RCU read lock. The tick asks
/// no placement policy: it holds no p->pi_lock.
pub(crate) fn energy_efficient_cpu(task: &Task, prev: Cpu, rcu: &rcu::Guard) -> c_int {
    crate::cfs::find_energy_efficient_cpu(task, prev, false, 1, false, rcu_read_side(rcu))
}

#[inline(always)]
fn rq_base(rq: &Rq) -> *const u8 {
    rq.as_ptr().cast_const().cast()
}

/// C `rq->active_balance`.
#[inline(always)]
fn active_balance(rq: &Rq) -> bool {
    // SAFETY: The runqueue is permanent; Clang located this int.
    unsafe { read_once::read_u32::<ACTIVE_BALANCE>(rq_base(rq)) != 0 }
}

/// C `rq->active_balance = value`.
///
/// # Safety
/// The caller holds the lock of the runqueue `rq`.
#[inline(always)]
unsafe fn set_active_balance(rq: *mut b::rq, value: c_int) {
    // SAFETY: The runqueue is permanent; Clang located this int; the caller holds its lock.
    unsafe { AtomicI32::from_ptr(rq.cast::<u8>().add(ACTIVE_BALANCE).cast()) }
        .store(value, Relaxed);
}

/// C `this_rq->avg_idle`.
pub(crate) fn avg_idle(rq: &RqLocked) -> u64 {
    // SAFETY: The runqueue is permanent; Clang located this u64.
    unsafe { read_once::read_u64::<AVG_IDLE>(rq_base(rq)) }
}

/// C `rq->ttwu_pending`, read without the lock.
pub(crate) fn ttwu_pending(rq: &Rq) -> bool {
    // SAFETY: The runqueue is permanent; Clang located this unsigned int.
    unsafe { read_once::read_u32::<TTWU_PENDING>(rq_base(rq)) != 0 }
}

/// C `atomic_read(&rq->nr_iowait)`.
pub(crate) fn nr_iowait(rq: &Rq) -> c_int {
    // SAFETY: The runqueue is permanent; Clang located this atomic_t.
    unsafe { read_once::read_u32::<NR_IOWAIT>(rq_base(rq)) as c_int }
}

/// C `sched_rt_runnable(rq)` (`rq->rt.rt_queued > 0`).
pub(crate) fn rt_runnable(rq: &RqLocked) -> bool {
    // SAFETY: The runqueue is permanent; Clang located this int; the borrow proves the lock.
    unsafe { read_once::read_u32::<RT_QUEUED>(rq_base(rq)) as c_int > 0 }
}

/// C `rq->misfit_task_load = 0`.
pub(crate) fn clear_misfit(rq: &RqLocked) {
    // SAFETY: The borrow proves the lock; Clang located this unsigned long.
    unsafe { AtomicUsize::from_ptr(rq.as_ptr().cast::<u8>().add(MISFIT_TASK_LOAD).cast()) }
        .store(0, Relaxed);
}

/// C `rq->idle_stamp = stamp`.
pub(crate) fn set_idle_stamp(rq: &RqLocked, stamp: u64) {
    // SAFETY: The borrow proves the lock; Clang located this u64.
    unsafe { AtomicU64::from_ptr(rq.as_ptr().cast::<u8>().add(IDLE_STAMP).cast()) }
        .store(stamp, Relaxed);
}

/// C `android_task_vendor_data(p)` as WALT's task state.
///
/// # Safety
/// `p` is a live task.
#[inline(always)]
unsafe fn wts(p: *const task_struct) -> *mut c::walt_task_struct {
    if core::ptr::eq(p, addr_of!(c::init_task)) {
        addr_of_mut!(c::vendor_data_pad).cast()
    } else {
        // SAFETY: GKI allocates the vendor area right after each task_struct but init_task's.
        unsafe { p.add(1).cast_mut().cast() }
    }
}

/// C `task_util(p)` (`wts->demand_scaled`).
#[inline(always)]
pub(crate) fn util(task: &Task) -> usize {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), demand_scaled) as usize }
}

/// C `wts->demand_scaled`.
#[inline(always)]
pub(crate) fn demand_scaled(task: &Task) -> u16 {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), demand_scaled) }
}

/// C `wts->iowaited`.
#[inline(always)]
pub(crate) fn iowaited(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), iowaited) }
}

/// C `wts->misfit`.
#[inline(always)]
pub(crate) fn misfit(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), misfit) }
}

/// C `walt_pipeline_low_latency_task(p)`.
#[inline(always)]
pub(crate) fn pipeline_low_latency(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), low_latency) & LOW_LATENCY_MASK != 0 }
}

/// C `task_in_related_thread_group(p)` (`rcu_access_pointer(wts->grp) != NULL`).
#[inline(always)]
pub(crate) fn in_group(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task and its vendor area allocated; only the pointer value
    // is compared.
    unsafe { !read!(wts(task.as_ptr()), grp).is_null() }
}

/// C `wts->last_enqueued_ts`.
pub(crate) fn last_enqueued(task: &Task) -> u64 {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), last_enqueued_ts) }
}

/// C `wts->last_wake_ts`.
pub(crate) fn last_wake(task: &Task) -> u64 {
    // SAFETY: The borrow keeps the task and its vendor area allocated.
    unsafe { read!(wts(task.as_ptr()), last_wake_ts) }
}

/// C `p->se.sched_delayed`.
#[inline(always)]
pub(crate) fn delayed(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { read!(task.as_ptr(), se.sched_delayed) != 0 }
}

/// C `READ_ONCE(p->__state) == TASK_RUNNING`.
#[inline(always)]
pub(crate) fn running(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { read!(task.as_ptr(), __state) == c::TASK_RUNNING }
}

/// C `task_on_cpu(rq, p)` (`p->on_cpu`).
///
/// # Safety
/// `p` is a live task.
#[inline(always)]
unsafe fn on_cpu(p: *const task_struct) -> bool {
    // SAFETY: As the caller guarantees.
    unsafe { read!(p, on_cpu) != 0 }
}

/// C `task_on_cpu(rq, p)` for a task of the locked runqueue.
#[inline(always)]
pub(crate) fn candidate_on_cpu(task: &Candidate<'_>) -> bool {
    // SAFETY: The lock keeps the task.
    unsafe { on_cpu(task.as_ptr()) }
}

/// C `walt_fair_task(p)`.
#[inline(always)]
pub(crate) fn fair(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated; the helper reads its class and priority.
    unsafe { c::walt_task_is_fair(task.as_ptr()) }
}

/// C `task_fits_max(p, cpu)`.
pub(crate) fn fits_max(task: &Task, cpu: Cpu) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_lb_task_fits_max(task.as_ptr(), cpu.raw()) }
}

/// C `per_task_boost(p)`.
pub(crate) fn boost(task: &Task) -> c_int {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_lb_per_task_boost(task.as_ptr()) }
}

/// C `walt_get_rtg_status(p)`.
pub(crate) fn rtg_status(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated; the helper takes the RCU read lock.
    unsafe { c::walt_lb_rtg_status(task.as_ptr()) }
}

/// C `task_reject_partialhalt_cpu(p, cpu)`.
pub(crate) fn reject_partialhalt(task: &Task, cpu: Cpu) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_lb_reject_partialhalt(task.as_ptr(), cpu.raw()) }
}

/// C `walt_oem_priority_task(p)`.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_priority_task(task: &Task) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_lb_oem_priority_task(task.as_ptr()) }
}

/// C `walt_oem_skip_migration_cpu(p, cpu)`, `p` NULL for none.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_skip_migration_cpu(task: Option<&Task>, cpu: Cpu) -> bool {
    let p = task.map_or(null_mut(), Task::as_ptr);
    // SAFETY: The borrow keeps the task allocated, or the hook gets NULL as from C.
    unsafe { c::walt_lb_oem_skip_migration_cpu(p, cpu.raw()) }
}

/// C `walt_oem_can_migrate_task(p, src_cpu, dst_cpu)`.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_can_migrate_task(task: &Task, src: c_int, dst: Cpu) -> bool {
    // SAFETY: The borrow keeps the task allocated.
    unsafe { c::walt_lb_oem_can_migrate_task(task.as_ptr(), src, dst.raw()) }
}

/// C `walt_oem_newidle_balance(this_rq)`, with the runqueue unlocked.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_newidle_balance(rq: &Unlocked<'_>) -> bool {
    // SAFETY: The runqueue is permanent; C calls the hook with it unlocked as well.
    unsafe { c::walt_lb_oem_newidle_balance(rq.rq.as_ptr().cast()) != 0 }
}

/// C `walt_oem_skip_balance_task(p, src_cpu, this_rq)`.
#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_skip_balance_task(task: &Task, src: Cpu, dst: &RqLocked) -> bool {
    // SAFETY: Both runqueue locks keep the task; the runqueue is permanent.
    unsafe { c::walt_lb_oem_skip_balance_task(task.as_ptr(), src.raw(), dst.as_ptr().cast()) }
}

/// C `trace_walt_find_busiest_queue(dst_cpu, busiest_cpu, src_mask)`.
pub(crate) fn trace_find_busiest_queue(dst: c_int, busiest: c_int, src_mask: c_ulong) {
    // SAFETY: The tracepoint copies three scalars.
    lunar::c_trace!(unsafe { c::rust_do_trace_walt_find_busiest_queue(dst, busiest, src_mask) });
}

/// The first word of a mask, as the trace events record it (`cpumask_bits(mask)[0]`).
pub(crate) fn first_word(mask: &Cpumask) -> c_ulong {
    // SAFETY: The borrow keeps the mask; one word is read.
    unsafe { read!(mask.as_raw(), bits[0]) }
}

/// C `trace_walt_nohz_balance_kick(rq)`.
pub(crate) fn trace_nohz_balance_kick(rq: &Rq) {
    // SAFETY: The tracepoint reads the permanent runqueue.
    lunar::c_trace!(unsafe { c::rust_do_trace_walt_nohz_balance_kick(rq.as_ptr().cast()) });
}

/// C `trace_walt_newidle_balance(this_cpu, busy_cpu, pulled_task, help_min_cap, enough_idle,
/// pulled_task_struct)`, with the newidle runqueue locked and pinned again.
pub(crate) fn trace_newidle_balance(
    rq: &Pinned<'_>,
    busy: c_int,
    pulled: c_int,
    help_min_cap: bool,
    enough_idle: bool,
    task: Option<Traced>,
) {
    let this = Cpu::of_rq(rq.rq).raw();
    let p = task.map_or(null_mut(), |task| task.0.as_ptr());
    // SAFETY: The tracepoint reads this CPU's runqueue, whose lock is held, and the pulled
    // task's pid, as C did: that task was attached here, though the runqueue lock was dropped
    // between the attach and this read.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_newidle_balance(this, busy, pulled, help_min_cap, enough_idle, p)
    });
}

/// C `trace_walt_oscillate(p, src_cpu, dst_cpu, oscillate_cpu, no_oscillate_reason)`.
pub(crate) fn trace_oscillate(task: Option<Traced>, src: c_int, dst: c_int, reason: c_int) {
    let p = task.map_or(null_mut(), |task| task.0.as_ptr());
    let oscillate = super::smart_freq::oscillate_cpu();
    // SAFETY: The tracepoint reads the task's pid, as C did after it dropped the runqueue lock
    // (and, once the stopper is queued, without a reference of its own).
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_oscillate(p, src, dst, oscillate, reason as c_uint)
    });
}

/// C `walt_smp_call_newidle_balance(cpu)`: runs newidle balance on `cpu` from an IPI.
pub(crate) fn call_newidle_balance(cpu: CpuId) {
    if super::avg::disabled() {
        return;
    }
    let Some(cpu) = Cpu::of(cpu) else {
        return;
    };
    let csd = NIB_CSD.slot(cpu.cpu.offset());
    // SAFETY: walt_lb_init() initialized every possible CPU's csd before WALT came up; the
    // function does not sleep.
    let _ = unsafe { c::smp_call_function_single_async(cpu.raw(), addr_of_mut!((*csd).0).cast()) };
}

/// C `rq->active_balance = 1; rq->push_cpu = dst_cpu; get_task_struct(p); wrq->push_task =
/// p;`.
///
/// # Safety
/// The caller holds the lock of `rq`, `task` is queued on it, and the runqueue is not
/// balancing.
unsafe fn push(rq: &RqLocked, cpu: Cpu, task: &Task, dst: Cpu) -> Push {
    let p = task.as_ptr();
    // SAFETY: As the caller guarantees; the reference taken goes to push_task, which the
    // stopper puts.
    unsafe {
        set_active_balance(rq.as_ptr(), 1);
        AtomicI32::from_ptr(rq.as_ptr().cast::<u8>().add(PUSH_CPU).cast())
            .store(dst.raw(), Relaxed);
        c::walt_lb_get_task(p);
        addr_of_mut!((*cpu.wrq()).push_task).write_volatile(p);
    }
    Push {
        task: NonNull::from(task).cast(),
        cpu,
    }
}

/// C `walt_detach_task(p, src_rq, dst_rq)`.
///
/// # Safety
/// The caller holds the lock of `src_rq`, `p` is queued on it and does not run, and `dst_rq`
/// is another runqueue.
unsafe fn detach(p: *mut task_struct, src_rq: *mut c_void, dst_rq: *mut c_void) {
    // SAFETY: As the caller guarantees.
    unsafe {
        c::walt_lb_check_delayed(p, src_rq, dst_rq);
        c::deactivate_task(src_rq, p, 0);
        c::set_task_cpu(p, Cpu::of_rq(Rq::from_raw(dst_rq.cast())).raw() as c_uint);
    }
}

/// C `walt_attach_task(p, rq)`.
///
/// # Safety
/// The caller holds the lock of `rq`, and `p` was detached to it.
unsafe fn attach(p: *mut task_struct, rq: *mut c_void) {
    // SAFETY: As the caller guarantees.
    unsafe {
        c::activate_task(rq, p, 0);
        c::wakeup_preempt(rq, p, 0);
    }
}

/// C `stop_walt_lb_active_migration()`: moves `push_task` from `busiest_rq` to `push_cpu`.
///
/// # Safety
/// Only the stopper of `busiest_rq`'s CPU runs this, as queued by [`Push::stop`], with
/// interrupts enabled.
unsafe fn active_migration(busiest_rq: *mut b::rq) -> c_int {
    // SAFETY: The stopper gets a permanent runqueue.
    let busiest = Cpu::of_rq(unsafe { Rq::from_raw(busiest_rq) });
    let base = busiest_rq.cast::<u8>();
    // SAFETY: Clang located this int; C reads it before the lock as well.
    let mut target_cpu = unsafe { read_once::read_u32::<PUSH_CPU>(base) } as c_int;
    // C indexes cpu_rq() with push_cpu, which the balancer set to a possible CPU.
    // SAFETY: As above.
    let target = Cpu::new(unsafe { PossibleCpu::new_unchecked(target_cpu as u32) });
    let target_rq: *mut c_void = target.rq().as_ptr().cast();
    let mut detached = false;
    // SAFETY: The stopper runs with interrupts enabled and holds no lock; the sequence below
    // is C's: the push_task reference that the balancer took is put here.
    unsafe {
        c::walt_lb_raw_lock_irq(busiest_rq.cast());
        let push_task = read!(busiest.wrq(), push_task);
        'out: {
            if !busiest.active() || !target.active() || push_task.is_null() {
                break 'out;
            }
            if busiest.id() != CpuId::current() || !active_balance(Rq::from_raw(busiest_rq)) {
                break 'out;
            }
            if Rq::from_raw(busiest_rq).nr_running() <= 1 {
                break 'out;
            }
            assert!(!core::ptr::eq(busiest_rq.cast(), target_rq));
            let task = Task::from_raw(push_task);
            if task.on_rq() == OnRq::Queued
                && running(task)
                && task.cpu() == busiest.raw() as u32
                && target.active()
                && task.cpus_ptr().test(target.id())
            {
                detach(push_task, busiest_rq.cast(), target_rq);
                detached = true;
            }
        }
        set_active_balance(busiest_rq, 0);
        target_cpu = read_once::read_u32::<PUSH_CPU>(base) as c_int;
        Cpu::new(PossibleCpu::new_unchecked(target_cpu as u32)).clear_reserved();
        addr_of_mut!((*busiest.wrq()).push_task).write_volatile(null_mut());
        c::walt_lb_raw_unlock(busiest_rq.cast());
        if detached {
            c::walt_lb_raw_lock(target_rq);
            attach(push_task, target_rq);
            c::walt_lb_raw_unlock(target_rq);
        }
        if !push_task.is_null() {
            c::walt_lb_put_task(push_task);
        }
        c::walt_lb_local_irq_enable();
    }
    0
}

/// The CPU stopper function of an active balance (`int stop_walt_lb_active_migration(void
/// *data)`).
///
/// # Safety
/// Only the CPU stopper calls it, with the runqueue that [`Push::stop`] queued it for.
#[lunar::c_fn(stop_walt_lb_active_migration)]
pub(crate) unsafe fn stop_walt_lb_active_migration_rust(data: *mut c_void) -> c_int {
    // SAFETY: As the caller guarantees.
    unsafe { active_migration(data.cast()) }
}

/// C `walt_lb_rotate_work_func()`: swaps the two tasks that a rotation picked.
///
/// # Safety
/// Only the workqueue calls it, with the work of [`ROTATE_WORKS`] that [`Rotation::queue`]
/// queued.
#[lunar::c_fn(walt_lb_rotate_work_func)]
pub(crate) unsafe fn walt_lb_rotate_work_func_rust(work: *mut b::work_struct) {
    let wr = work.cast::<RotateWork>();
    // SAFETY: The work is the first field of its per-CPU RotateWork, whose fields the rotation
    // set before it queued the work, with a reference to each task; the sequence is C's.
    unsafe {
        let src_task = (*wr).src_task;
        let dst_task = (*wr).dst_task;
        let src_cpu = (*wr).src_cpu;
        let dst_cpu = (*wr).dst_cpu;
        let src = Cpu::new(PossibleCpu::new_unchecked(src_cpu as u32));
        let dst = Cpu::new(PossibleCpu::new_unchecked(dst_cpu as u32));
        let _ = c::migrate_swap(src_task, dst_task, dst_cpu, src_cpu);
        c::walt_lb_put_task(src_task);
        c::walt_lb_put_task(dst_task);
        let src_rq = src.rq().as_ptr();
        let dst_rq = dst.rq().as_ptr();
        let flags = c::walt_lb_double_lock_irqsave(src_rq.cast(), dst_rq.cast());
        set_active_balance(dst_rq, 0);
        set_active_balance(src_rq, 0);
        c::walt_lb_double_unlock_irqrestore(src_rq.cast(), dst_rq.cast(), flags);
        src.clear_reserved();
        dst.clear_reserved();
    }
}

/// C `walt_smp_newidle_balance()`: newidle balance on this CPU after an unhalt.
///
/// # Safety
/// Only the IPI of [`call_newidle_balance`] calls it, with interrupts off.
#[lunar::c_fn(walt_smp_newidle_balance)]
pub(crate) unsafe fn walt_smp_newidle_balance_rust(ignored: *mut c_void) {
    let _ = ignored;
    let cpu = Cpu::of(CpuId::current());
    if super::avg::quiet() {
        return;
    }
    // A CPU that runs code is possible.
    let Some(cpu) = cpu else {
        return;
    };
    let rq = cpu.rq().as_ptr();
    let mut rf = MaybeUninit::<b::rq_flags>::uninit();
    let mut pulled: c_int = 0;
    let mut done: c_int = 0;
    // SAFETY: The IPI runs with interrupts off on this CPU, holding no runqueue lock; rq_lock()
    // initializes rf, which the pinned state passes back to C until rq_unlock().
    unsafe {
        c::walt_lb_rq_lock(rq.cast(), rf.as_mut_ptr().cast());
        c::update_rq_clock(rq.cast());
        let pinned = Pinned {
            rq: RqLocked::from_raw(rq),
            rf: rf.as_mut_ptr(),
        };
        let _pinned = crate::lb::newidle_balance(pinned, &mut pulled, &mut done, true);
        c::resched_curr(rq.cast());
        c::walt_lb_rq_unlock(rq.cast(), rf.as_mut_ptr().cast());
    }
}

/// Picks the busiest runqueue of `group` for the load balance of `dst_cpu`.
#[lunar::hook(android_rvh_find_busiest_queue)]
fn find_busiest_queue(
    _data: &(),
    dst_cpu: c_int,
    group: *mut b::sched_group,
    env_cpus: &Cpumask,
    busiest: &mut Option<&'static Rq>,
    done: &mut c_int,
) {
    // SAFETY: The catalogue passes a group of the RCU-protected domain tree, whose span the
    // caller's RCU read lock keeps.
    let span = unsafe { Cpumask::as_ref(c::walt_lb_group_span(group.cast())) };
    let rcu = ReadSide(PhantomData);
    crate::lb::find_busiest_queue(dst_cpu, span, env_cpus, busiest, done, rcu);
}

/// Balances this CPU before it goes idle.
#[lunar::hook(android_rvh_sched_newidle_balance)]
fn sched_newidle_balance(
    _data: &(),
    rq: &RqLocked,
    rf: *mut b::rq_flags,
    pulled_task: &mut c_int,
    done: &mut c_int,
) {
    // The scheduler holds and pinned the lock with rf; the states consume the borrow, so
    // nothing reaches the runqueue as locked while the lock is dropped.
    let pinned = Pinned { rq, rf };
    let _pinned = crate::lb::sched_newidle_balance(pinned, pulled_task, done);
}

/// Picks the idle CPU that balances for the others.
#[lunar::hook(android_rvh_find_new_ilb)]
fn find_new_ilb(_data: &(), mask: &Cpumask, ilb: &mut IlbSlot) {
    match new_ilb(mask) {
        None => (),
        Some(Some(cpu)) => ilb.set(cpu),
        Some(None) => ilb.clear(),
    }
}

/// Registers the balancer's hooks and initializes its work and IPI data (`void
/// walt_lb_init(void)`), from WALT's one-shot initialization.
#[no_mangle]
pub(crate) extern "C" fn walt_lb_init() {
    static NONE: () = ();
    for cpu in super::possible_cpus() {
        let work = ROTATE_WORKS.slot(cpu.offset());
        // SAFETY: The per-CPU work is idle; INIT_WORK() initializes it.
        unsafe { c::walt_lb_init_rotate_work(addr_of_mut!((*work).w)) };
    }
    // SAFETY: WALT's one-shot initializer calls this, and WALT never unloads: its probes and
    // the static data stay. C registered the same probes with NULL data, ignoring failures.
    unsafe {
        let _ = register::<sched_nohz_balancer_kick::Hook>(&NONE);
        let _ = register::<can_migrate_task::Hook>(&NONE);
        let _ = register::<find_busiest_queue::Hook>(&NONE);
        let _ = register::<sched_newidle_balance::Hook>(&NONE);
        let _ = register::<find_new_ilb::Hook>(&NONE);
    }
    for cpu in super::possible_cpus() {
        let csd = NIB_CSD.slot(cpu.offset());
        // SAFETY: The per-CPU csd is idle; INIT_CSD() initializes it.
        unsafe { c::walt_lb_init_csd(addr_of_mut!((*csd).0).cast(), cpu.id() as c_int) };
    }
}

/// The balancer entry of WALT's scheduler tick (`void walt_lb_tick(struct rq *rq)`).
///
/// # Safety
/// walt.c calls it from the tick of `rq`'s CPU, with interrupts off and no runqueue lock held.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_lb_tick(rq: *mut b::rq) {
    // SAFETY: As the caller guarantees: the tick interrupted rq->curr, which cannot change or
    // exit until it returns.
    let tick = unsafe {
        let rq = Rq::from_raw(rq);
        Tick {
            cpu: Cpu::of_rq(rq),
            rq,
            curr: Task::from_raw(rq.curr_ptr()),
        }
    };
    crate::lb::tick(&tick);
}

/// The read side that the RCU read lock `_rcu` provides.
pub(crate) fn rcu_read_side(_rcu: &rcu::Guard) -> ReadSide<'_> {
    ReadSide(PhantomData)
}

/// The read side of a caller that C or the scheduler vouches for.
///
/// # Safety
/// Interrupts stay off, or the caller holds the RCU read lock, for `'a`.
pub(crate) unsafe fn assume_read_side<'a>() -> ReadSide<'a> {
    ReadSide(PhantomData)
}

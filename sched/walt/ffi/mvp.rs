// SPDX-License-Identifier: GPL-2.0-only

//! The MVP queue of each WALT runqueue (`walt_rq.mvp_tasks`, linked through the tasks'
//! `mvp_list` nodes) and its operations under the runqueue lock, WALT's per-task MVP state, the
//! runqueue task counts, the fair class hooks whose arguments stay raw, the C entry points that
//! walt.c calls under a runqueue lock and the C helpers they call.

use core::{
    mem::offset_of,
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
use lunar::{
    bindings::{
        self as b,
        list_head,
        task_struct, //
    },
    cpu::PossibleCpu,
    ffi::{
        c_int,
        c_uint, //
    },
    sched::RqLocked,
    sync::read_once,
    task::Task,
    vendor_hook::register_restricted as register, //
};

use super::generated as c;

pub(crate) mod locking;

/// Reads a field of a C object once, as C reads it.
macro_rules! read {
    ($ptr:expr, $($field:tt)+) => {
        addr_of!((*$ptr).$($field)+).read_volatile()
    };
}

/// C `WALT_NOT_MVP`.
pub(crate) const NOT_MVP: c_int = c::walt_mvp_abi_WALT_MVP_ABI_NOT_MVP as c_int;

/// C `WALT_RTG_MVP`.
pub(crate) const RTG: c_int = c::walt_mvp_abi_WALT_MVP_ABI_RTG as c_int;

/// C `WALT_BINDER_MVP`.
pub(crate) const BINDER: c_int = c::walt_mvp_abi_WALT_MVP_ABI_BINDER as c_int;

/// C `WALT_TASK_BOOST_MVP`.
pub(crate) const TASK_BOOST: c_int = c::walt_mvp_abi_WALT_MVP_ABI_TASK_BOOST as c_int;

/// C `WALT_LL_MVP`.
pub(crate) const LL: c_int = c::walt_mvp_abi_WALT_MVP_ABI_LL as c_int;

/// C `WALT_PIPELINE_MVP`.
pub(crate) const PIPELINE: c_int = c::walt_mvp_abi_WALT_MVP_ABI_PIPELINE as c_int;

/// C `WALT_MVP_SLICE`, an `unsigned int`.
pub(crate) const SLICE: u32 = c::walt_mvp_abi_WALT_MVP_ABI_SLICE as u32;

/// C `WALT_MVP_LIMIT`, an `unsigned int`.
pub(crate) const LIMIT: u32 = c::walt_mvp_abi_WALT_MVP_ABI_LIMIT as u32;

/// C `TASK_BOOST_STRICT_MAX`.
pub(crate) const BOOST_STRICT_MAX: c_int = c::task_boost_type_TASK_BOOST_STRICT_MAX as c_int;

/// C `MAX_RT_PRIO`.
pub(crate) const MAX_RT_PRIO: c_int = c::walt_mvp_abi_WALT_MVP_ABI_MAX_RT_PRIO as c_int;

/// C `WALT_LOW_LATENCY_BINDER_BIT`.
pub(crate) const BINDER_BIT: u8 = c::walt_mvp_abi_WALT_MVP_ABI_BINDER_BIT as u8;

/// C `WALT_TRAILBLAZER_BIT`.
pub(crate) const TRAILBLAZER_BIT: u32 = c::walt_mvp_abi_WALT_MVP_ABI_TRAILBLAZER_BIT as u32;

/// C `WALT_GIANT_BIT`.
pub(crate) const GIANT_BIT: u32 = c::walt_mvp_abi_WALT_MVP_ABI_GIANT_BIT as u32;

/// C `WALT_LOW_LATENCY_PROCFS_BIT`.
const PROCFS_BIT: u8 = c::walt_mvp_abi_WALT_MVP_ABI_PROCFS_BIT as u8;

/// C `RQCF_UPDATED`.
const RQCF_UPDATED: u32 = c::walt_mvp_abi_WALT_MVP_ABI_RQCF_UPDATED as u32;

/// The offset of `mvp_list` in `struct walt_task_struct` (C `container_of()`).
const NODE: usize = offset_of!(c::walt_task_struct, mvp_list);

// Offsets of the runqueue fields that the queue reads, from Clang (ffi/mvp.h).
const RQ_CLOCK: usize = c::walt_mvp_layout_LUNAR_MVP_RQ_CLOCK as usize;
const RQ_CLOCK_UPDATE_FLAGS: usize = c::walt_mvp_layout_LUNAR_MVP_RQ_CLOCK_UPDATE_FLAGS as usize;

// The type that each read uses has the size of the C field.
const _: () = {
    use core::mem::size_of;

    assert!(c::walt_mvp_layout_LUNAR_MVP_RQ_CLOCK_SIZE as usize == size_of::<u64>());
    assert!(c::walt_mvp_layout_LUNAR_MVP_RQ_CLOCK_UPDATE_FLAGS_SIZE as usize == size_of::<u32>());
};

/// A task with its WALT data (C `p` and `android_task_vendor_data(p)`), as the MVP queue, the
/// binder hooks and the runqueue counts read and write it.
///
/// The scalars are C-shared: plain accesses in C, relaxed atomics of the same width here. walt.c
/// and the MVP queue change the MVP state of a queued task under its runqueue lock; the binder
/// hooks change `boost` and `low_latency` without a lock, racing as in C.
#[derive(Clone, Copy)]
pub(crate) struct MvpTask<'a> {
    task: &'a Task,
    wts: *mut c::walt_task_struct,
}

impl<'a> MvpTask<'a> {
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

    #[inline(always)]
    fn node(self) -> *mut list_head {
        // SAFETY: The task's WALT data lives as long as the task; only the address is taken.
        unsafe { addr_of_mut!((*self.wts).mvp_list) }
    }

    /// C `wts->mvp_prio`.
    #[inline(always)]
    pub(crate) fn mvp_prio(self) -> c_int {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, mvp_prio) }
    }

    /// C `wts->mvp_prio = prio`.
    #[inline(always)]
    pub(crate) fn set_mvp_prio(self, prio: c_int) {
        // SAFETY: The task's WALT data lives as long as the task; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wts).mvp_prio)) }.store(prio, Relaxed);
    }

    /// C `wts->total_exec`: the runtime since the task became MVP.
    #[inline(always)]
    pub(crate) fn total_exec(self) -> u64 {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, total_exec) }
    }

    #[inline(always)]
    pub(crate) fn set_total_exec(self, value: u64) {
        // SAFETY: The task's WALT data lives as long as the task; an aligned u64.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.wts).total_exec)) }.store(value, Relaxed);
    }

    /// C `wts->sum_exec_snapshot_for_total`.
    #[inline(always)]
    pub(crate) fn total_snapshot(self) -> u64 {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, sum_exec_snapshot_for_total) }
    }

    #[inline(always)]
    pub(crate) fn set_total_snapshot(self, value: u64) {
        // SAFETY: The task's WALT data lives as long as the task; an aligned u64.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.wts).sum_exec_snapshot_for_total)) }
            .store(value, Relaxed);
    }

    /// C `wts->sum_exec_snapshot_for_slice`.
    #[inline(always)]
    pub(crate) fn slice_snapshot(self) -> u64 {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, sum_exec_snapshot_for_slice) }
    }

    #[inline(always)]
    pub(crate) fn set_slice_snapshot(self, value: u64) {
        // SAFETY: The task's WALT data lives as long as the task; an aligned u64.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.wts).sum_exec_snapshot_for_slice)) }
            .store(value, Relaxed);
    }

    /// C `p->se.sum_exec_runtime`, which only changes under the task's runqueue lock.
    #[inline(always)]
    pub(crate) fn runtime(self) -> u64 {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { read!(self.task.as_ptr(), se.sum_exec_runtime) }
    }

    /// Whether the task's MVP node is on a queue (C `!list_empty(&wts->mvp_list) &&
    /// wts->mvp_list.next`): WALT zeroes the node of a new task before it initializes it.
    #[inline(always)]
    pub(crate) fn linked(self) -> bool {
        // SAFETY: The task's WALT data lives as long as the task.
        let next = unsafe { read!(self.wts, mvp_list.next) };
        next != self.node() && !next.is_null()
    }

    /// C `p->on_cpu`, an `int`.
    #[inline(always)]
    pub(crate) fn on_cpu(self) -> c_int {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { read!(self.task.as_ptr(), on_cpu) }
    }

    /// C `READ_ONCE(p->__state) == TASK_RUNNING`.
    #[inline(always)]
    pub(crate) fn running(self) -> bool {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { read!(self.task.as_ptr(), __state) == c::TASK_RUNNING }
    }

    /// C `p->group_leader->prio`, read without a lock as C does.
    #[inline(always)]
    pub(crate) fn leader_prio(self) -> c_int {
        // SAFETY: The borrow keeps the task allocated; its group leader stays allocated while
        // the task lives (a leader that exits first is reaped after its last thread), and
        // de_thread() replaces it only during an exec, racing as in C.
        unsafe {
            let leader = read!(self.task.as_ptr(), group_leader);
            read!(leader, prio)
        }
    }

    /// C `wts->boost`, the plain field (not `per_task_boost()`).
    #[inline(always)]
    pub(crate) fn boost(self) -> c_int {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, boost) }
    }

    #[inline(always)]
    pub(crate) fn set_boost(self, boost: c_int) {
        // SAFETY: The task's WALT data lives as long as the task; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wts).boost)) }.store(boost, Relaxed);
    }

    /// C `per_task_boost(p)`, which also ends an expired boost period.
    #[inline(always)]
    pub(crate) fn per_task_boost(self) -> c_int {
        super::lb::boost(self.task)
    }

    /// C `wts->low_latency`.
    #[inline(always)]
    pub(crate) fn low_latency(self) -> u8 {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, low_latency) }
    }

    #[inline(always)]
    pub(crate) fn set_low_latency(self, flags: u8) {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { AtomicU8::from_ptr(addr_of_mut!((*self.wts).low_latency)) }.store(flags, Relaxed);
    }

    /// C `walt_pipeline_low_latency_task(p)`.
    #[inline(always)]
    pub(crate) fn pipeline_low_latency(self) -> bool {
        super::lb::pipeline_low_latency(self.task)
    }

    /// C `walt_procfs_low_latency_task(p)`.
    #[inline(always)]
    pub(crate) fn procfs_low_latency(self) -> bool {
        self.low_latency() & PROCFS_BIT != 0 && self.below_threshold()
    }

    /// C `walt_binder_low_latency_task(p)`.
    #[inline(always)]
    pub(crate) fn binder_low_latency(self) -> bool {
        self.low_latency() & BINDER_BIT != 0 && self.below_threshold()
    }

    /// C `task_util(p) < sysctl_walt_low_latency_task_threshold`, in `unsigned long`.
    #[inline(always)]
    fn below_threshold(self) -> bool {
        let threshold = addr_of!(c::sysctl_walt_low_latency_task_threshold).cast();
        // SAFETY: The sysctl storage is a permanent unsigned int, read as C reads it.
        let threshold = unsafe { read_once::read_u32::<0>(threshold) };
        super::lb::util(self.task) < threshold as usize
    }

    /// C `task_in_related_thread_group(p)`.
    #[inline(always)]
    pub(crate) fn in_group(self) -> bool {
        super::lb::in_group(self.task)
    }

    /// C `task_rtg_high_prio(p)`: `p->prio <= sysctl_walt_rtg_cfs_boost_prio` compares the int
    /// as an `unsigned int`.
    #[inline(always)]
    pub(crate) fn rtg_high_prio(self) -> bool {
        if !self.in_group() {
            return false;
        }
        // SAFETY: The borrow keeps the task allocated; the sysctl storage is permanent; both are
        // read as C reads them.
        let (prio, limit) = unsafe {
            (
                read!(self.task.as_ptr(), prio),
                addr_of!(c::sysctl_walt_rtg_cfs_boost_prio).read_volatile(),
            )
        };
        prio as u32 <= limit
    }

    /// C `wts->rtg_high_prio`: whether the runqueue counted the task as a related thread group
    /// task of high priority when walt.c enqueued it.
    #[inline(always)]
    pub(crate) fn counted_rtg_high_prio(self) -> bool {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, rtg_high_prio) }
    }

    #[inline(always)]
    pub(crate) fn set_counted_rtg_high_prio(self, value: bool) {
        // SAFETY: The task's WALT data lives as long as the task; a C bool.
        unsafe { AtomicBool::from_ptr(addr_of_mut!((*self.wts).rtg_high_prio)) }
            .store(value, Relaxed);
    }

    /// C `wts->misfit`.
    #[inline(always)]
    pub(crate) fn misfit(self) -> bool {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, misfit) }
    }

    /// C `walt_flag_test(p, feature)`.
    #[inline(always)]
    pub(crate) fn flag(self, feature: u32) -> bool {
        // SAFETY: The task's WALT data lives as long as the task.
        unsafe { read!(self.wts, flags) & feature != 0 }
    }

    /// C `walt_lunar_boost_mvp_grant(p, mvp_prio, walt_prio)`, which only a built-in WALT with
    /// core/boost reports.
    #[inline(always)]
    pub(crate) fn boost_grant(self, mvp_prio: c_int, walt_prio: c_int) {
        if cfg!(all(CONFIG_LUNAR_CORE_BOOST, not(MODULE))) {
            // SAFETY: The borrow keeps the task allocated.
            unsafe { c::walt_mvp_boost_grant(self.task.as_ptr(), mvp_prio, walt_prio) };
        }
    }

    /// C `walt_lunar_boost_mvp_drop(p)`, as [`boost_grant`](Self::boost_grant).
    #[inline(always)]
    pub(crate) fn boost_drop(self) {
        if cfg!(all(CONFIG_LUNAR_CORE_BOOST, not(MODULE))) {
            // SAFETY: The borrow keeps the task allocated.
            unsafe { c::walt_mvp_boost_drop(self.task.as_ptr()) };
        }
    }

    /// C `walt_oem_task_priority(p)`.
    #[inline(always)]
    pub(crate) fn oem_priority(self) -> c_int {
        // SAFETY: The borrow keeps the task allocated.
        unsafe { c::walt_mvp_oem_task_priority(self.task.as_ptr()) }
    }

    /// C `walt_oem_trace_enqueue_priority(p, &mvp_prio)`.
    #[inline(always)]
    pub(crate) fn oem_trace_enqueue_priority(self, prio: &mut c_int) {
        // SAFETY: The borrow keeps the task allocated; the output is an exclusive local.
        unsafe { c::walt_mvp_oem_trace_enqueue_priority(self.task.as_ptr(), prio) };
    }
}

/// The WALT state of a runqueue whose lock the borrow proves (C `rq` and `&per_cpu(walt_rq,
/// cpu_of(rq))`): its MVP queue, the queue's throttle and the runqueue's task counts.
///
/// The scalars are C-shared: walt.c and other CPUs read them without the lock, so they are
/// relaxed atomics of the same width here. The queue's links change only through [`Linked`]
/// and [`Unlinked`] (and [`Next::pick_mvp`] reads them), under the lock.
#[derive(Clone, Copy)]
pub(crate) struct WaltRq<'a> {
    rq: &'a RqLocked,
    wrq: *mut c::walt_rq,
}

impl<'a> WaltRq<'a> {
    #[inline(always)]
    pub(crate) fn of(rq: &'a RqLocked) -> Self {
        // SAFETY: Every runqueue belongs to a possible CPU.
        let cpu = unsafe { PossibleCpu::new_unchecked(rq.cpu()) };
        Self {
            rq,
            wrq: cpu.offset().ptr(addr_of_mut!(c::walt_rq)),
        }
    }

    #[inline(always)]
    pub(crate) fn rq(self) -> &'a RqLocked {
        self.rq
    }

    #[inline(always)]
    fn head(self) -> *mut list_head {
        // SAFETY: The CPU's WALT runqueue is permanent; only the address is taken.
        unsafe { addr_of_mut!((*self.wrq).mvp_tasks) }
    }

    /// C `wrq->skip_mvp`: the runqueue throttles its MVP tasks.
    #[inline(always)]
    pub(crate) fn skip(self) -> bool {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, skip_mvp) }
    }

    #[inline(always)]
    pub(crate) fn set_skip(self, skip: bool) {
        // SAFETY: The CPU's WALT runqueue is permanent; a C bool.
        unsafe { AtomicBool::from_ptr(addr_of_mut!((*self.wrq).skip_mvp)) }.store(skip, Relaxed);
    }

    /// C `wrq->mvp_arrival_time`: when the first MVP task of a run of them was picked, 0 when
    /// none.
    #[inline(always)]
    pub(crate) fn arrival(self) -> u64 {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, mvp_arrival_time) }
    }

    #[inline(always)]
    pub(crate) fn set_arrival(self, time: u64) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned u64.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.wrq).mvp_arrival_time)) }
            .store(time, Relaxed);
    }

    /// C `wrq->mvp_throttle_time`: when the throttle started, 0 when none.
    #[inline(always)]
    pub(crate) fn throttle(self) -> u64 {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, mvp_throttle_time) }
    }

    #[inline(always)]
    pub(crate) fn set_throttle(self, time: u64) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned u64.
        unsafe { AtomicU64::from_ptr(addr_of_mut!((*self.wrq).mvp_throttle_time)) }
            .store(time, Relaxed);
    }

    /// C `wrq->num_mvp_tasks`.
    #[inline(always)]
    pub(crate) fn count(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, num_mvp_tasks) }
    }

    #[inline(always)]
    pub(crate) fn set_count(self, count: c_int) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wrq).num_mvp_tasks)) }
            .store(count, Relaxed);
    }

    /// C `wrq->mvp_tasks.next == &wts->mvp_list`: `task` is the first task of the queue.
    #[inline(always)]
    pub(crate) fn heads(self, task: MvpTask<'_>) -> bool {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, mvp_tasks.next) == task.node() }
    }

    /// The running task (C `rq->curr`).
    #[inline(always)]
    pub(crate) fn curr(self) -> MvpTask<'a> {
        MvpTask::new(self.rq.curr())
    }

    /// The running task if its MVP node is linked (C `!list_empty(&wts->mvp_list) &&
    /// wts->mvp_list.next` of `rq->curr`).
    #[inline(always)]
    pub(crate) fn linked_curr(self) -> Option<Linked<'a>> {
        // SAFETY: The running task is on this runqueue.
        unsafe { self.linked(self.curr()) }
    }

    /// `task` if its MVP node is linked.
    ///
    /// # Safety
    /// `task` is queued on this runqueue or runs on it, so that a linked node is on this
    /// runqueue's MVP queue: WALT links the node of a task enqueued here, unlinks it when the task
    /// leaves (dequeue, migration) and nowhere else.
    #[inline(always)]
    unsafe fn linked(self, task: MvpTask<'a>) -> Option<Linked<'a>> {
        task.linked().then_some(Linked { wrq: self, task })
    }

    /// C `rq->clock_update_flags & RQCF_UPDATED`.
    #[inline(always)]
    pub(crate) fn clock_updated(self) -> bool {
        // SAFETY: The runqueue is permanent; Clang located this unsigned int.
        let flags = unsafe { read_once::read_u32::<RQ_CLOCK_UPDATE_FLAGS>(self.base()) };
        flags & RQCF_UPDATED != 0
    }

    /// C `update_rq_clock(rq)`.
    #[inline(always)]
    pub(crate) fn update_clock(self) {
        // SAFETY: The borrow proves the lock that the function requires.
        unsafe { c::update_rq_clock(self.rq.as_ptr().cast()) };
    }

    /// C `rq->clock`, the plain field (not `rq_clock()`, which also checks the update flags).
    #[inline(always)]
    pub(crate) fn clock(self) -> u64 {
        // SAFETY: The runqueue is permanent; Clang located this u64.
        unsafe { read_once::read_u64::<RQ_CLOCK>(self.base()) }
    }

    /// C `resched_curr(rq)`.
    #[inline(always)]
    pub(crate) fn resched(self) {
        // SAFETY: The borrow proves the lock that the function requires.
        unsafe { c::resched_curr(self.rq.as_ptr().cast()) };
    }

    /// C `walt_lockdep_assert_rq(rq, NULL)`, which does nothing without CONFIG_LOCKDEP.
    #[inline(always)]
    pub(crate) fn assert_held(self) {
        #[cfg(CONFIG_LOCKDEP)]
        // SAFETY: The runqueue is permanent; the helper only checks its lock.
        unsafe {
            c::walt_mvp_assert_rq(self.rq.as_ptr().cast())
        };
    }

    #[inline(always)]
    fn base(self) -> *const u8 {
        self.rq.as_ptr().cast_const().cast()
    }

    /// C `wrq->walt_stats.nr_big_tasks`.
    #[inline(always)]
    pub(crate) fn nr_big(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, walt_stats.nr_big_tasks) }
    }

    #[inline(always)]
    pub(crate) fn set_nr_big(self, nr: c_int) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wrq).walt_stats.nr_big_tasks)) }
            .store(nr, Relaxed);
    }

    /// C `wrq->walt_stats.nr_rtg_high_prio_tasks`, an `unsigned int`.
    #[inline(always)]
    pub(crate) fn nr_rtg_high_prio(self) -> c_uint {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, walt_stats.nr_rtg_high_prio_tasks) }
    }

    #[inline(always)]
    pub(crate) fn set_nr_rtg_high_prio(self, nr: c_uint) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned unsigned int.
        unsafe { AtomicU32::from_ptr(addr_of_mut!((*self.wrq).walt_stats.nr_rtg_high_prio_tasks)) }
            .store(nr, Relaxed);
    }

    /// C `wrq->walt_stats.nr_trailblazer_tasks`.
    #[inline(always)]
    pub(crate) fn nr_trailblazer(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, walt_stats.nr_trailblazer_tasks) }
    }

    #[inline(always)]
    pub(crate) fn set_nr_trailblazer(self, nr: c_int) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wrq).walt_stats.nr_trailblazer_tasks)) }
            .store(nr, Relaxed);
    }

    /// C `wrq->walt_stats.nr_giant_tasks`.
    #[inline(always)]
    pub(crate) fn nr_giant(self) -> c_int {
        // SAFETY: The CPU's WALT runqueue is permanent.
        unsafe { read!(self.wrq, walt_stats.nr_giant_tasks) }
    }

    #[inline(always)]
    pub(crate) fn set_nr_giant(self, nr: c_int) {
        // SAFETY: The CPU's WALT runqueue is permanent; an aligned int.
        unsafe { AtomicI32::from_ptr(addr_of_mut!((*self.wrq).walt_stats.nr_giant_tasks)) }
            .store(nr, Relaxed);
    }

    /// C `BUG_ON(wrq->walt_stats.nr_big_tasks < 0); BUG_ON(wrq->walt_stats.nr_trailblazer_tasks
    /// < 0);`, which the caller reaches only once a count went negative.
    #[cold]
    pub(crate) fn check_counts(self) {
        // SAFETY: The CPU's WALT runqueue is permanent; the helper reads the two counts.
        unsafe { c::walt_mvp_check_stats(self.wrq) };
    }
}

/// A task of the locked runqueue whose MVP node is on that runqueue's MVP queue.
///
/// Only [`WaltRq::linked_curr`] and the C entries, under walt.c's guarantee, make one. A second
/// token of the same node, which a second call can make, cannot break the list: the operations
/// leave the node linked or pointing to itself, and on such a node they only skew the count,
/// as calling the C functions twice did.
pub(crate) struct Linked<'a> {
    wrq: WaltRq<'a>,
    task: MvpTask<'a>,
}

impl<'a> Linked<'a> {
    #[inline(always)]
    pub(crate) fn wrq(&self) -> WaltRq<'a> {
        self.wrq
    }

    #[inline(always)]
    pub(crate) fn task(&self) -> MvpTask<'a> {
        self.task
    }

    /// Takes the node off the queue (C `list_del_init(&wts->mvp_list)`).
    #[inline(always)]
    pub(crate) fn unlink(self) -> MvpTask<'a> {
        // SAFETY: The lock is held and the node is on this runqueue's queue (or points to
        // itself, which list_del_init() leaves unchanged).
        unsafe { c::walt_mvp_list_del_init(self.task.node()) };
        self.task
    }

    /// Moves the task behind the other tasks of its rank (C `list_del(&wts->mvp_list);
    /// wrq->num_mvp_tasks--; walt_cfs_insert_mvp_task(wrq, wts, false);`).
    #[inline(always)]
    pub(crate) fn requeue(self) -> Linked<'a> {
        // SAFETY: The lock is held and the node is on this runqueue's queue (or points to
        // itself); list_del() poisons it and the insert links it again right away.
        unsafe { c::walt_mvp_list_del(self.task.node()) };
        self.wrq.set_count(self.wrq.count().wrapping_sub(1));
        Unlinked {
            wrq: self.wrq,
            task: self.task,
        }
        .insert(false)
    }
}

/// A task that walt.c enqueues on the locked runqueue, whose MVP node is on no queue.
pub(crate) struct Unlinked<'a> {
    wrq: WaltRq<'a>,
    task: MvpTask<'a>,
}

impl<'a> Unlinked<'a> {
    #[inline(always)]
    pub(crate) fn task(&self) -> MvpTask<'a> {
        self.task
    }

    /// Queues the task by its `mvp_prio`, higher first (C `walt_cfs_insert_mvp_task(wrq, wts,
    /// at_front)`): ahead of the first task of a lower rank, or with `at_front` (the task runs)
    /// ahead of the first of its own rank, and counts it.
    #[inline(always)]
    pub(crate) fn insert(self, at_front: bool) -> Linked<'a> {
        let head = self.wrq.head();
        let prio = self.task.mvp_prio();
        // SAFETY: The lock is held: the queue's nodes are tasks of this runqueue that stay
        // linked and allocated while it is held. This node is on no queue.
        unsafe {
            let mut pos = read!(head, next);
            while pos != head {
                let queued = pos
                    .cast::<u8>()
                    .wrapping_sub(NODE)
                    .cast::<c::walt_task_struct>();
                let queued_prio = read!(queued, mvp_prio);
                if at_front {
                    if prio >= queued_prio {
                        break;
                    }
                } else if prio > queued_prio {
                    break;
                }
                pos = read!(pos, next);
            }
            c::walt_mvp_list_add(self.task.node(), read!(pos, prev));
        }
        self.wrq.set_count(self.wrq.count().wrapping_add(1));
        Linked {
            wrq: self.wrq,
            task: self.task,
        }
    }
}

/// The task that `pick_next_task_fair()` is about to run on the locked runqueue (the
/// `android_rvh_replace_next_task_fair` hook's `*p`: NULL or a task queued on it), which the
/// hook may replace by the first task of the runqueue's MVP queue.
pub(crate) struct Next<'a> {
    wrq: WaltRq<'a>,
    slot: *mut *mut task_struct,
}

impl<'a> Next<'a> {
    #[inline(always)]
    pub(crate) fn wrq(&self) -> WaltRq<'a> {
        self.wrq
    }

    /// C `*p`, `None` for NULL.
    #[inline(always)]
    pub(crate) fn task(&self) -> Option<&'a Task> {
        // SAFETY: The slot is the caller's local for the call; it holds NULL or a task queued on
        // the locked runqueue, which the lock keeps allocated.
        unsafe {
            let task = self.slot.read();
            (!task.is_null()).then(|| Task::from_raw(task))
        }
    }

    /// Picks the first task of the MVP queue (C `list_first_entry(&wrq->mvp_tasks, ...)`, then
    /// `*p = mvp`); `None` when the queue is empty (C `list_empty(&wrq->mvp_tasks)`).
    #[inline(always)]
    pub(crate) fn pick_mvp(&mut self) -> Option<MvpTask<'a>> {
        let head = self.wrq.head();
        // SAFETY: The lock is held: the first node is that of a task queued on this runqueue,
        // which stays allocated while it is held; the slot is the caller's local, which takes
        // such a task.
        unsafe {
            let first = read!(head, next);
            if first == head {
                return None;
            }
            let wts = first
                .cast::<u8>()
                .wrapping_sub(NODE)
                .cast::<c::walt_task_struct>();
            let task = owner(wts);
            self.slot.write(task);
            Some(MvpTask {
                task: Task::from_raw(task),
                wts,
            })
        }
    }

    /// C `walt_oem_replace_next_task_fair(rq, p, &handled, prev)`.
    #[inline(always)]
    pub(crate) fn oem_replace(&mut self, handled: &mut bool, prev: &Task) {
        // SAFETY: The hook's arguments are passed on unchanged: the lock is held, the slot is
        // the caller's local, prev stays allocated; the output is an exclusive local.
        unsafe {
            c::walt_mvp_oem_replace_next_task_fair(
                self.wrq.rq.as_ptr().cast(),
                self.slot,
                handled,
                prev.as_ptr(),
            )
        };
    }
}

/// The wakeup that `check_preempt_wakeup_fair()` asks the hook about: the locked runqueue, the
/// task that wakes on it and the scheduling entities that CFS compares.
pub(crate) struct Wakeup<'a> {
    rq: &'a RqLocked,
    task: &'a Task,
    wake_flags: c_int,
    se: *mut b::sched_entity,
    pse: *mut b::sched_entity,
}

impl<'a> Wakeup<'a> {
    #[inline(always)]
    pub(crate) fn rq(&self) -> &'a RqLocked {
        self.rq
    }

    #[inline(always)]
    pub(crate) fn task(&self) -> &'a Task {
        self.task
    }

    /// C `walt_oem_check_preempt_wakeup(rq, p, preempt, nopreempt, wake_flags, se, pse)`.
    #[inline(always)]
    pub(crate) fn oem_check(&self, preempt: &mut bool, nopreempt: &mut bool) {
        // SAFETY: The hook's arguments are passed on unchanged: the lock is held, the entities
        // are the caller's for the call; the outputs are the caller's distinct locals.
        unsafe {
            c::walt_mvp_oem_check_preempt_wakeup(
                self.rq.as_ptr().cast(),
                self.task.as_ptr(),
                preempt,
                nopreempt,
                self.wake_flags,
                self.se.cast(),
                self.pse.cast(),
            )
        };
    }
}

/// The WALT data of `task` (C `android_task_vendor_data(p)`).
///
/// # Safety
/// `task` is an allocated task.
#[inline(always)]
unsafe fn vendor(task: *mut task_struct) -> *mut c::walt_task_struct {
    if core::ptr::eq(task, addr_of!(c::init_task)) {
        addr_of_mut!(c::vendor_data_pad).cast()
    } else {
        // SAFETY: GKI allocates the vendor area right after each task_struct but init_task's.
        unsafe { task.add(1).cast() }
    }
}

/// The task of WALT data (C `wts_to_ts(wts)`).
///
/// # Safety
/// `wts` is the WALT data of an allocated task.
#[inline(always)]
unsafe fn owner(wts: *mut c::walt_task_struct) -> *mut task_struct {
    if core::ptr::eq(wts.cast_const().cast(), addr_of!(c::vendor_data_pad)) {
        addr_of_mut!(c::init_task)
    } else {
        // SAFETY: The vendor area of any other task follows its task_struct.
        unsafe { wts.cast::<task_struct>().sub(1) }
    }
}

/// C `rq_of(task)->curr == ...` checks of the pick: `p->on_cpu`, `p->on_rq` and `task_cpu(p)`
/// against the locked runqueue, reported with C's text (`WALT_BUG()`).
#[cold]
pub(crate) fn report_pick(rq: &RqLocked, task: &Task) {
    // SAFETY: The lock is held and keeps the task allocated; the helper reads both.
    unsafe { c::walt_mvp_report_pick(rq.as_ptr().cast(), task.as_ptr()) };
}

/// C `p->on_cpu`.
#[inline(always)]
pub(crate) fn on_cpu(task: &Task) -> c_int {
    MvpTask::new(task).on_cpu()
}

/// C `walt_oem_trace_privilege_state(rq, &privilege_disable)`.
#[inline(always)]
pub(crate) fn oem_trace_privilege_state(rq: &RqLocked, disable: &mut bool) {
    // SAFETY: The lock is held; the output is an exclusive local.
    unsafe { c::walt_mvp_oem_trace_privilege_state(rq.as_ptr().cast(), disable) };
}

/// C `trace_walt_cfs_deactivate_mvp_task(p, wts, limit)`.
#[inline(always)]
pub(crate) fn trace_deactivate(task: MvpTask<'_>, limit: u32) {
    // SAFETY: The tracepoint reads the task and its WALT data during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_cfs_deactivate_mvp_task(task.task.as_ptr(), task.wts, limit)
    });
}

/// C `trace_walt_cfs_mvp_pick_next(p, wts, limit)`.
#[inline(always)]
pub(crate) fn trace_pick_next(task: MvpTask<'_>, limit: u32) {
    // SAFETY: The tracepoint reads the task and its WALT data during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_cfs_mvp_pick_next(task.task.as_ptr(), task.wts, limit)
    });
}

/// C `trace_walt_cfs_mvp_wakeup_nopreempt(p, wts, limit)`.
#[inline(always)]
pub(crate) fn trace_wakeup_nopreempt(task: MvpTask<'_>, limit: u32) {
    // SAFETY: The tracepoint reads the task and its WALT data during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_cfs_mvp_wakeup_nopreempt(task.task.as_ptr(), task.wts, limit)
    });
}

/// C `trace_walt_cfs_mvp_wakeup_preempt(p, wts, limit)`.
#[inline(always)]
pub(crate) fn trace_wakeup_preempt(task: MvpTask<'_>, limit: u32) {
    // SAFETY: The tracepoint reads the task and its WALT data during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_walt_cfs_mvp_wakeup_preempt(task.task.as_ptr(), task.wts, limit)
    });
}

/// Registers the two fair class hooks for good, ignoring failures as C did.
pub(crate) fn register_hooks() {
    static NONE: () = ();
    // SAFETY: walt_cfs_init() calls this from WALT's one-shot initialization, and WALT never
    // unloads: its probes and the static data stay. C registered the same probes with NULL
    // data.
    unsafe {
        let _ = register::<check_preempt_wakeup_fair::Hook>(&NONE);
        let _ = register::<replace_next_task_fair::Hook>(&NONE);
    }
}

/// C `walt_cfs_enqueue_task()`: queues the fair task `p` that walt.c enqueues on `rq` as an MVP
/// task when it is one.
///
/// # Safety
/// walt.c calls it from its enqueue hook with the lock of `rq` held, for a fair task `p` that it
/// enqueues on `rq`, whose MVP node is on no queue: the dequeue took it off, or it never was on
/// one. A double enqueue (an upstream bug, which walt.c reports and still passes on) breaks this
/// as it broke the C list_add().
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cfs_enqueue_task(rq: *mut b::rq, p: *mut task_struct) {
    // SAFETY: As the caller guarantees.
    let (rq, task) = unsafe { (RqLocked::from_raw(rq), Task::from_raw(p)) };
    crate::mvp::enqueue_task(Unlinked {
        wrq: WaltRq::of(rq),
        task: MvpTask::new(task),
    });
}

/// C `walt_cfs_dequeue_task()`: takes the fair task `p` that walt.c dequeues from `rq` off the
/// MVP queue.
///
/// # Safety
/// walt.c calls it from its dequeue hook with the lock of `rq` held, for a fair task `p` that it
/// dequeues from `rq`.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cfs_dequeue_task(rq: *mut b::rq, p: *mut task_struct) {
    // SAFETY: As the caller guarantees.
    let (rq, task) = unsafe { (RqLocked::from_raw(rq), Task::from_raw(p)) };
    let wrq = WaltRq::of(rq);
    let task = MvpTask::new(task);
    // SAFETY: The task is queued on the locked runqueue until this returns.
    let linked = unsafe { wrq.linked(task) };
    crate::mvp::dequeue_task(task, linked);
}

/// C `walt_cfs_tick()`: charges the running MVP task of `rq` in the scheduler tick.
///
/// # Safety
/// walt.c calls it from the scheduler tick (`android_rvh_tick_entry`) with the lock of `rq`
/// held, when the running task is a fair task.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cfs_tick(rq: *mut b::rq) {
    // SAFETY: As the caller guarantees.
    let rq = unsafe { RqLocked::from_raw(rq) };
    crate::mvp::tick(WaltRq::of(rq));
}

/// C `walt_cfs_deactivate_mvp_task()`: takes `p` off the MVP queue of `rq`.
///
/// # Safety
/// walt.c calls it from its yield hook with the lock of `rq` held, for the running task `p`,
/// whose MVP node it found linked (`!list_empty(&wts->mvp_list) && wts->mvp_list.next`).
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cfs_deactivate_mvp_task(rq: *mut b::rq, p: *mut task_struct) {
    // SAFETY: As the caller guarantees: the running task's linked node is on this runqueue's
    // queue.
    let task = unsafe {
        Linked {
            wrq: WaltRq::of(RqLocked::from_raw(rq)),
            task: MvpTask::new(Task::from_raw(p)),
        }
    };
    crate::mvp::deactivate(task);
}

/// C `inc_rq_walt_stats()`: counts the fair task `p` that walt.c enqueues on `rq`.
///
/// # Safety
/// walt.c calls it from its enqueue hook with the lock of `rq` held, for a fair task `p` that it
/// enqueues on `rq`.
#[no_mangle]
pub(crate) unsafe extern "C" fn inc_rq_walt_stats(rq: *mut b::rq, p: *mut task_struct) {
    // SAFETY: As the caller guarantees.
    let (rq, task) = unsafe { (RqLocked::from_raw(rq), Task::from_raw(p)) };
    crate::mvp::inc_stats(WaltRq::of(rq), MvpTask::new(task));
}

/// C `dec_rq_walt_stats()`: uncounts the fair task `p` that walt.c dequeues from `rq`.
///
/// # Safety
/// walt.c calls it from its dequeue hook with the lock of `rq` held, for a fair task `p` that it
/// dequeues from `rq`.
#[no_mangle]
pub(crate) unsafe extern "C" fn dec_rq_walt_stats(rq: *mut b::rq, p: *mut task_struct) {
    // SAFETY: As the caller guarantees.
    let (rq, task) = unsafe { (RqLocked::from_raw(rq), Task::from_raw(p)) };
    crate::mvp::dec_stats(WaltRq::of(rq), MvpTask::new(task));
}

/// Decides whether a task that wakes on a runqueue preempts its running task.
#[lunar::hook(android_rvh_check_preempt_wakeup_fair)]
fn check_preempt_wakeup_fair(
    _data: &(),
    rq: &RqLocked,
    task: &Task,
    preempt: &mut bool,
    nopreempt: &mut bool,
    wake_flags: c_int,
    se: *mut b::sched_entity,
    pse: *mut b::sched_entity,
) {
    let wakeup = Wakeup {
        rq,
        task,
        wake_flags,
        se,
        pse,
    };
    crate::mvp::check_preempt_wakeup_fair(&wakeup, preempt, nopreempt);
}

/// Runs the first task of the runqueue's MVP queue next.
#[lunar::hook(android_rvh_replace_next_task_fair)]
fn replace_next_task_fair(_data: &(), rq: &RqLocked, next: *mut *mut task_struct, prev: &Task) {
    // The catalogue lends next as the caller's local for the call, holding NULL or a task
    // queued on rq.
    let mut next = Next {
        wrq: WaltRq::of(rq),
        slot: next,
    };
    crate::mvp::replace_next_task_fair(&mut next, prev);
}

// SPDX-License-Identifier: GPL-2.0-only

//! The C-visible halt masks, the exported pause and resume calls, the kernel queries of the
//! restricted placement hooks, and the drain of a halted CPU's runqueue in its stopper.

use core::{
    marker::PhantomData,
    mem::MaybeUninit,
    ptr::{
        self,
        addr_of,
        null_mut, //
    }, //
};
use lunar::{
    bindings::{
        cpumask,
        list_head,
        task_struct, //
    },
    cpu::PossibleCpu,
    cpumask::{
        CpuId,
        Cpumask,
        Static, //
    },
    ffi::{
        c_int,
        c_uint,
        c_void, //
    },
    kthread::Context,
    task::Task,
    vendor_hook::register_restricted as register, //
};

use super::generated as c;
use crate::halt::{
    get_nohz_timer_target,
    is_cpu_allowed,
    rto_next_cpu,
    set_cpus_allowed_by_task,
    Kind, //
};

/// C `MAX_RT_PRIO - 1`, the FIFO priority of the drain thread.
pub(crate) const DRAIN_PRIORITY: i32 = c::walt_halt_abi_WALT_HALT_DRAIN_PRIORITY as i32;

/// C `CONFIG_NR_CPUS`, the size of a `struct cpumask`.
pub(crate) const NR_CPUS: usize = lunar::bindings::CONFIG_NR_CPUS as usize;

/// C `PARTIAL_HALT_CAP`, the row of `freq_cap` that a partial halt sets.
pub(crate) const PARTIAL_CAP: usize = c::walt_halt_abi_WALT_HALT_PARTIAL_CAP as usize;

/// Proof that the code runs as the CPU stopper function of [`drain`] (C `drain_rq_cpu_stop()`
/// under `stop_one_cpu()`): preemption is off and every other task of this CPU is preempted.
/// Only [`drain`] makes one, inside the function it hands to the stopper.
struct Stopper {
    _not_send: PhantomData<*mut ()>,
}

impl Stopper {
    /// C `drain_rq_cpu_stop()`: moves every task off this CPU's runqueue.
    fn drain(self) {
        // SAFETY: The stopper runs this on its CPU with preemption off (the token); the
        // runqueue of this CPU is permanent, and the rq lock is taken here as C did, then
        // released with the same saved flags.
        unsafe {
            let rq = c::walt_halt_this_rq();
            let cpu = c::walt_halt_cpu_of(rq);
            let mut rf = MaybeUninit::<c::rq_flags>::zeroed().assume_init();
            c::walt_halt_rq_lock_irqsave(rq, &mut rf);
            // The lock is pinned; migrate_tasks() unlocks and repins it.
            migrate_tasks(rq, &mut rf);
            // __balance_callbacks() can unlock and relock the runqueue: unpin.
            c::walt_halt_rq_unpin_lock(rq, &mut rf);
            // Run the callbacks gathered so far before unlocking, so that a later rq_lock()
            // finds rq->balance_callback at its default.
            c::walt_halt_clear_enqueue_counter(cpu);
            c::walt_halt_balance_callbacks(rq);
            if c::walt_halt_enqueue_counter(cpu) != 0 {
                c::walt_halt_report_reenqueue(cpu);
            }
            // No longer pinned: a raw unlock with the flags of the lock.
            c::walt_halt_raw_rq_unlock_irqrestore(rq, rf.flags);
        }
    }
}

/// C `__cpu_halt_mask`: the CPUs that are halted. walt.h's `cpu_halt_mask` and `cpu_halted()`
/// read it; it changes with atomic bit operations under `halt_lock`.
#[no_mangle]
pub(crate) static __cpu_halt_mask: Static = Static::new();

/// C `__cpu_partial_halt_mask`: the CPUs that are partially halted.
#[no_mangle]
pub(crate) static __cpu_partial_halt_mask: Static = Static::new();

/// The mask of the CPUs halted with `kind`.
#[inline(always)]
pub(crate) fn mask(kind: Kind) -> &'static Static {
    match kind {
        Kind::Halt => &__cpu_halt_mask,
        Kind::Partial => &__cpu_partial_halt_mask,
    }
}

/// C `cpu_halt_mask`.
#[inline(always)]
pub(crate) fn halted() -> &'static Static {
    &__cpu_halt_mask
}

/// C `cpu_partial_halt_mask`.
#[inline(always)]
pub(crate) fn partly_halted() -> &'static Static {
    &__cpu_partial_halt_mask
}

/// A CPU below `nr_cpu_ids` as the C index it is.
#[inline(always)]
fn raw(cpu: CpuId) -> c_int {
    i32::from(cpu)
}

/// The CPU number of a possible CPU.
#[inline(always)]
pub(crate) fn id(cpu: PossibleCpu) -> CpuId {
    // SAFETY: A possible CPU is below nr_cpu_ids.
    unsafe { CpuId::from_u32_unchecked(cpu.id()) }
}

/// Whether `halt_cpus_start` or `halt_cpus` may record (C `trace_halt_cpus_enabled()`).
#[inline(always)]
pub(crate) fn trace_enabled() -> bool {
    // SAFETY: The helper tests the static key of the event.
    unsafe { c::walt_halt_trace_enabled() }
}

/// C `trace_halt_cpus_start(cpus, halt)`.
#[inline(always)]
pub(crate) fn trace_start(cpus: &Cpumask, halt: u8) {
    // SAFETY: The tracepoint reads the mask and the permanent halt masks during the call.
    lunar::c_trace!(unsafe { c::rust_do_trace_halt_cpus_start(cpus.as_raw().cast(), halt) });
}

/// C `trace_halt_cpus(cpus, start_time, halt, err, client)`.
#[inline(always)]
pub(crate) fn trace_done(cpus: &Cpumask, start: u64, halt: u8, err: i32, client: u32) {
    // SAFETY: The tracepoint reads the mask and the permanent halt masks during the call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_halt_cpus(cpus.as_raw().cast(), start, halt, err, client)
    });
}

/// C `sched_clock()`.
#[inline(always)]
pub(crate) fn clock() -> u64 {
    // SAFETY: The scheduler clock can be read in any context.
    unsafe { c::sched_clock() }
}

/// C `wmb()`.
#[inline(always)]
pub(crate) fn wmb() {
    // SAFETY: A write barrier only.
    unsafe { c::walt_halt_wmb() }
}

/// C `system_32bit_el0_cpumask()`.
pub(crate) fn el0_32bit() -> &'static Cpumask {
    // SAFETY: The function returns a permanent mask (the possible mask or a static one).
    unsafe { Cpumask::as_ref(c::system_32bit_el0_cpumask().cast()) }
}

/// C `is_state1()`.
pub(crate) fn state1() -> bool {
    // SAFETY: The helper reads permanent masks.
    unsafe { c::walt_halt_is_state1() }
}

/// C `cpu_cluster(cpu)->id`.
pub(crate) fn cluster_id(cpu: CpuId) -> usize {
    // SAFETY: WALT publishes the cluster of every CPU below nr_cpu_ids before the pause calls
    // and the hooks can run; the cluster is permanent.
    unsafe { c::walt_halt_cluster_id(raw(cpu)) as usize }
}

/// C `&cpu_cluster(cpu)->cpus`.
pub(crate) fn cluster_cpus(cpu: CpuId) -> &'static Cpumask {
    // SAFETY: As in `cluster_id`; the cluster mask does not change after topology setup.
    unsafe { Cpumask::as_ref(c::walt_halt_cluster_cpus(raw(cpu)).cast()) }
}

/// C `walt_smp_call_newidle_balance(cpu)`.
pub(crate) fn kick(cpu: CpuId) {
    super::lb::call_newidle_balance(cpu);
}

/// C `pr_debug("halt_cpus failure ret=%d cpus=%*pbl\n", ...)`.
pub(crate) fn debug_failure(ret: i32, cpus: &Cpumask) {
    // SAFETY: The helper prints the mask during the call.
    unsafe { c::walt_halt_debug_failure(ret, cpus.as_raw().cast()) }
}

/// C `pr_err("Error creating walt drain thread\n")`, without a prefix as C printed it.
pub(crate) fn thread_error() {
    // SAFETY: A print with no arguments.
    unsafe { c::walt_halt_thread_error() }
}

/// C `set_current_state(TASK_INTERRUPTIBLE); schedule(); set_current_state(TASK_RUNNING);`.
pub(crate) fn sleep(_ctx: &Context) {
    // SAFETY: The context proves a kernel thread, which may sleep here; the caller holds no
    // lock.
    unsafe { c::walt_halt_drain_sleep() }
}

/// C `available_idle_cpu(cpu)`.
pub(crate) fn idle(cpu: CpuId) -> bool {
    // SAFETY: The function reads the runqueue of a CPU below nr_cpu_ids.
    unsafe { c::available_idle_cpu(raw(cpu)) != 0 }
}

/// C `housekeeping_cpu(cpu, HK_TYPE_TIMER)`.
pub(crate) fn housekeeping(cpu: CpuId) -> bool {
    // SAFETY: The helper tests a bit of a permanent mask.
    unsafe { c::walt_halt_housekeeping(raw(cpu)) }
}

/// C `housekeeping_cpumask(HK_TYPE_TIMER)`.
pub(crate) fn housekeeping_mask() -> &'static Cpumask {
    // SAFETY: The housekeeping masks are permanent (cpu_possible_mask without isolation).
    unsafe { Cpumask::as_ref(c::walt_halt_housekeeping_mask().cast()) }
}

/// C `cpu_dying_mask`.
pub(crate) fn dying() -> &'static Cpumask {
    // SAFETY: The dying mask is permanent; hotplug changes it with atomic bit operations.
    unsafe { Cpumask::as_ref(c::walt_halt_dying_mask().cast()) }
}

/// C `&cpus_paused_by_us` or `&cpus_part_paused_by_us`, core control's claims.
pub(crate) fn claims(partial: bool) -> &'static Cpumask {
    let mask = if partial {
        addr_of!(c::cpus_part_paused_by_us)
    } else {
        addr_of!(c::cpus_paused_by_us)
    };
    // SAFETY: Both claim masks are permanent; core control changes them with atomic
    // read-modify-writes and C reads them unlocked, as here.
    unsafe { Cpumask::as_ref(mask.cast()) }
}

/// C `cpumask_any_and_distribute(src1p, src2p)`.
pub(crate) fn any_and_distribute(first: &Cpumask, second: &Cpumask) -> c_uint {
    // SAFETY: The function reads both masks during the call.
    unsafe { c::walt_halt_any_and_distribute(first.as_raw().cast(), second.as_raw().cast()) }
}

/// C `cpumask_next(n, srcp)`, for any `n` as C takes it (`-1` starts at the first CPU).
pub(crate) fn next(n: c_int, mask: &Cpumask) -> c_int {
    // SAFETY: cpumask_next() bounds the search by nr_cpu_ids for every n.
    unsafe { c::walt_halt_cpumask_next(n, mask.as_raw().cast()) as c_int }
}

/// C `p->flags & PF_KTHREAD`.
pub(crate) fn kthread(task: &Task) -> bool {
    // SAFETY: The hook's lock keeps the task; the flags are a word.
    unsafe { c::walt_halt_kthread(task.as_ptr()) }
}

/// C `p->migration_disabled` (`is_migration_disabled(p)`).
pub(crate) fn migration_disabled(task: &Task) -> bool {
    // SAFETY: The hook's lock keeps the task.
    unsafe { c::walt_halt_migration_disabled(task.as_ptr()) }
}

/// C `is_compat_thread(task_thread_info(p)) && p->in_execve`.
pub(crate) fn compat_execve(task: &Task) -> bool {
    // SAFETY: The hook's lock keeps the task.
    unsafe { c::walt_halt_compat_execve(task.as_ptr()) }
}

/// C `stop_one_cpu(cpu, drain_rq_cpu_stop, NULL)`: drains the runqueue of `cpu` in its stopper
/// and waits. Call it where C may sleep, without a lock.
pub(crate) fn drain(cpu: CpuId) -> c_int {
    let run = || {
        Stopper {
            _not_send: PhantomData,
        }
        .drain();
        Ok(())
    };
    match lunar::cpu::stop_one(u32::from(cpu), &run) {
        Ok(()) => 0,
        Err(error) => error.to_errno(),
    }
}

/// C `detach_one_task_core()`: takes `p` off the runqueue as if it were migrating, onto
/// `tasks`.
///
/// # Safety
/// The caller holds the lock of `rq` in the stopper, `p` is queued on `rq` and `tasks` is a
/// live list head.
unsafe fn detach_one_task_core(p: *mut task_struct, rq: *mut c_void, tasks: *mut list_head) {
    // SAFETY: As the caller guarantees.
    unsafe {
        c::walt_halt_assert_rq(rq, p);
        c::walt_halt_set_migrating(p);
        c::deactivate_task(rq, p, 0);
        c::walt_halt_list_add(p, tasks);
    }
}

/// C `attach_tasks_core()`: puts the tasks of `tasks` back on `rq`.
///
/// # Safety
/// The caller holds the lock of `rq` in the stopper, and `tasks` holds tasks that
/// [`detach_one_task_core`] took off `rq`.
unsafe fn attach_tasks_core(tasks: *mut list_head, rq: *mut c_void) {
    // SAFETY: As the caller guarantees.
    unsafe {
        c::walt_halt_assert_rq(rq, null_mut());
        while !c::walt_halt_list_empty(tasks) {
            let p = c::walt_halt_list_take(tasks);
            c::walt_halt_check_rq(p, rq);
            c::activate_task(rq, p, 0);
            c::walt_halt_set_queued(p);
        }
    }
}

/// C `migrate_tasks()`: moves every task but the stopper off `dead_rq`, keeping per-CPU
/// kernel threads (and tasks that may not migrate) on it. Sleeping tasks move when they wake.
///
/// Called with the lock of `dead_rq` held and pinned with `rf`, which it unlocks and repins on
/// the way; it returns with the lock held and pinned again. The runqueue may unlock because the
/// CPU is not active, so the load balancer leaves it alone, and the stopper runs.
///
/// # Safety
/// Only [`Stopper::drain`] calls it, with the lock of this CPU's runqueue `dead_rq` held and
/// pinned with `rf`.
unsafe fn migrate_tasks(dead_rq: *mut c_void, rf: &mut c::rq_flags) {
    let mut rq = dead_rq;
    let mut percpu_kthreads = MaybeUninit::<list_head>::uninit();
    let tasks = percpu_kthreads.as_mut_ptr();
    let mut num_pinned_kthreads: u32 = 1;
    // SAFETY: rq_flags is plain data; C copies it by assignment.
    let mut orf: c::rq_flags = unsafe { ptr::read(rf) };
    // SAFETY: The caller holds the lock of rq, pinned with rf; every runqueue and the tasks
    // queued on it are live while their lock is held. The stopper keeps this CPU from calling
    // schedule() until the stop task is restored at the end. The unlock/relock sequence is C's.
    unsafe {
        c::walt_halt_list_init(tasks);
        let stop = c::walt_halt_rq_stop(rq);
        // Fudge the selection so that the loop below does not get stuck on the stop task.
        c::walt_halt_set_rq_stop(rq, null_mut());
        // put_prev_task() and pick_next_task() need an up-to-date rq->clock[_task].
        c::update_rq_clock(rq);
        c::walt_halt_note_clock_update(&mut orf);
        loop {
            // This thread runs: stop when it is the only one left.
            if c::walt_halt_nr_running(rq) == 1 {
                break;
            }
            lunar::branch! {
                android16_6_12 => {
                    let next = c::pick_task(rq);
                }
                android17_6_18 => {
                    // 6.18 pick_task() takes the rq flags and may ask for a retry (RETRY_TASK).
                    let next = c::pick_task(rq, rf);
                    if next as usize == usize::MAX {
                        continue;
                    }
                }
            }
            if c::walt_is_idle_task(next) {
                break;
            }
            // There is no iterator over the tasks: take the kthread off the runqueue to go on.
            if c::walt_halt_per_cpu_kthread(next) {
                detach_one_task_core(next, rq, tasks);
                num_pinned_kthreads += 1;
                continue;
            }
            // Holding pi_lock or the rq lock stabilizes the task's cpus_mask: drop the rq lock to
            // take pi_lock first.
            c::walt_halt_rq_unlock(rq, rf);
            c::walt_halt_pi_lock(next);
            c::walt_halt_raw_rq_lock(rq);
            c::walt_halt_rq_repin_lock(rq, rf);
            // Inside the stopper nothing should have changed the task.
            if !c::walt_halt_task_rq_is(next, rq) || !c::walt_halt_task_on_rq_queued(next) {
                c::walt_halt_pi_unlock(next);
                continue;
            }
            let dest_cpu = c::select_fallback_rq(c::walt_halt_cpu_of(dead_rq), next);
            if c::walt_halt_cpu_of(rq) != dest_cpu && !c::walt_halt_migration_disabled(next) {
                // Only perform a required migration.
                rq = c::__migrate_task(rq, rf, next, dest_cpu);
                if rq != dead_rq {
                    c::walt_halt_rq_unlock(rq, rf);
                    rq = dead_rq;
                    ptr::copy_nonoverlapping(&orf, rf, 1);
                    c::walt_halt_raw_rq_lock(rq);
                    c::walt_halt_rq_repin_lock(rq, rf);
                }
            } else {
                detach_one_task_core(next, rq, tasks);
                num_pinned_kthreads += 1;
            }
            c::walt_halt_pi_unlock(next);
        }
        if num_pinned_kthreads > 1 {
            attach_tasks_core(tasks, rq);
        }
        c::walt_halt_set_rq_stop(rq, stop);
    }
}

/// The mask that a pause or resume call gets, which it changes with atomic bit operations as C
/// does (`cpus will be modified`).
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
unsafe fn request<'a>(cpus: *mut cpumask) -> &'a Static {
    // SAFETY: `Static` is a transparent mask; its shared borrow only reads the mask or changes
    // single bits atomically, which the caller's mask allows.
    unsafe { &*cpus.cast_const().cast::<Static>() }
}

/// Registers the four placement hooks for good, ignoring failures as C did.
pub(crate) fn register_hooks() {
    static NONE: () = ();
    // SAFETY: WALT's one-shot initializer calls this after module init has returned, and WALT
    // never unloads: its probes and the static data stay. C registered the same probes with
    // NULL data.
    unsafe {
        let _ = register::<get_nohz_timer_target::Hook>(&NONE);
        let _ = register::<set_cpus_allowed_by_task::Hook>(&NONE);
        let _ = register::<rto_next_cpu::Hook>(&NONE);
        let _ = register::<is_cpu_allowed::Hook>(&NONE);
    }
}

/// Halts `cpus` for `client`; returns `-EAGAIN` before WALT is up.
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
#[lunar::export(c_header)]
unsafe fn walt_pause_cpus(cpus: *mut cpumask, client: c::pause_client) -> c_int {
    // SAFETY: As the caller guarantees.
    crate::halt::pause(unsafe { request(cpus) }, client, Kind::Halt)
}

/// Partially halts `cpus` for `client`; returns `-EAGAIN` before WALT is up.
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
#[lunar::export(c_header)]
unsafe fn walt_partial_pause_cpus(cpus: *mut cpumask, client: c::pause_client) -> c_int {
    // SAFETY: As the caller guarantees.
    crate::halt::pause(unsafe { request(cpus) }, client, Kind::Partial)
}

/// Drops the halt votes of `client` on `cpus`; returns `-EAGAIN` before WALT is up.
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
#[lunar::export(c_header)]
unsafe fn walt_resume_cpus(cpus: *mut cpumask, client: c::pause_client) -> c_int {
    // SAFETY: As the caller guarantees.
    crate::halt::resume(unsafe { request(cpus) }, client, Kind::Halt)
}

/// Drops the partial halt votes of `client` on `cpus`; returns `-EAGAIN` before WALT is up.
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
#[lunar::export(c_header)]
unsafe fn walt_partial_resume_cpus(cpus: *mut cpumask, client: c::pause_client) -> c_int {
    // SAFETY: As the caller guarantees.
    crate::halt::resume(unsafe { request(cpus) }, client, Kind::Partial)
}

/// C `cpus_halted_by_client()`: whether `client` has fully halted one of `cpus`. A C
/// definition calls it, so that the entry keeps the kCFI type of the C prototype, which
/// names `enum pause_client`.
///
/// # Safety
/// `cpus` points to a mask that stays valid for the call.
#[lunar::c_fn(cpus_halted_by_client)]
pub(crate) unsafe fn cpus_halted_by_client_rust(
    cpus: *mut cpumask,
    client: c::pause_client,
) -> bool {
    // SAFETY: As the caller guarantees.
    crate::halt::halted_by(unsafe { Cpumask::as_ref(cpus) }, client)
}

/// C `walt_halt_init()`, from WALT's one-shot initialization work.
#[no_mangle]
pub(crate) extern "C" fn walt_halt_init() {
    crate::halt::init();
}

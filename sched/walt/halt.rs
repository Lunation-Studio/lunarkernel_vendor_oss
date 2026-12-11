// SPDX-License-Identifier: GPL-2.0-only

//! CPU halting for WALT's pause clients: the per-CPU client votes, the halt and partial-halt
//! masks, the thread that drains halted runqueues, and the restricted hooks that keep tasks,
//! timers and realtime pushes off halted CPUs.
#![deny(unsafe_code)]
use core::sync::atomic::{
    AtomicU8,
    Ordering::Relaxed, //
};
use lunar::{
    cpu::{
        PossibleCpu,
        Slot, //
    },
    cpumask::{
        self,
        CpuId,
        Cpumask,
        StackCpumask,
        Static, //
    },
    ffi::{
        c_int,
        c_uint, //
    },
    kthread::{
        Context,
        KThread,
        ThreadFn, //
    },
    prelude::*,
    sched,
    sync::{
        rcu,
        RawSpin, //
    },
    task::Task, //
};

use crate::ffi::{
    boost,
    config,
    halt as ffi, //
};

/// C `CONFIG_NR_CPUS`: the votes have a slot for every CPU number a mask can hold.
const NR_CPUS: usize = crate::ffi::halt::NR_CPUS;

/// No vote of any client.
const NO_VOTES: [AtomicU8; 2] = [AtomicU8::new(0), AtomicU8::new(0)];

/// C `enum pause_type`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Halt = 0,
    Partial = 1,
}

/// What `halt_lock` protects besides the votes: the drain thread, once it has started (C
/// `walt_drain_thread`).
struct Halt {
    drain: Option<KThread<Drain>>,
}

/// The drain thread's body (C `try_drain_rqs()`).
struct Drain;

impl ThreadFn for Drain {
    fn run(&self, ctx: &Context) -> i32 {
        while !ctx.should_stop() {
            let mut pending = PENDING.lock_irqsave();
            if pending.weight() != 0 {
                let mut local = StackCpumask::new_zero();
                pending.copy(&mut local);
                drop(pending);
                for cpu in local.iter() {
                    let _ = cpu_drain_rq(cpu);
                }
                pending = PENDING.lock_irqsave();
                pending.andnot_with(&local);
            }
            drop(pending);
            ffi::sleep(ctx);
        }
        0
    }
}

/// C `halt_lock`, taken with interrupts saved so that the calls work from non-preemptible
/// context.
static HALT: RawSpin<Halt> = RawSpin::new(c"halt_lock", Halt { drain: None });

/// C `per_cpu(halt_state, cpu).client_vote_mask[type]`, indexed by CPU number. Changed under
/// `halt_lock`; [`halted_by`] reads it without the lock, as C does.
static VOTES: [[AtomicU8; 2]; NR_CPUS] = [NO_VOTES; NR_CPUS];

/// C `drain_data.cpus_to_drain` under `walt_drain_pending_lock`.
static PENDING: RawSpin<Static> = RawSpin::new(c"walt_drain_pending_lock", Static::new());

static DRAIN: Drain = Drain;

fn votes(cpu: CpuId, kind: Kind) -> &'static AtomicU8 {
    &VOTES[u32::from(cpu) as usize][kind as usize]
}

/// C `cpu_halted(cpu)` for a C CPU number, which may be out of range (no CPU there is halted).
fn halted(cpu: i64) -> bool {
    u32::try_from(cpu)
        .ok()
        .and_then(CpuId::from_u32)
        .is_some_and(|cpu| ffi::halted().test(cpu))
}

/// C `cpu_drain_rq()`.
fn cpu_drain_rq(cpu: CpuId) -> c_int {
    if !cpumask::online().test(cpu) {
        return 0;
    }
    if ffi::idle(cpu) {
        return 0;
    }
    // This schedules: not in atomic context.
    ffi::drain(cpu)
}

/// C `restrict_cpus_and_freq()`.
fn restrict_cpus_and_freq(cpus: &Cpumask) {
    let mut restrict = StackCpumask::new_zero();
    cpus.copy(&mut restrict);
    let caps = config::freq_cap().row(ffi::PARTIAL_CAP);
    if cpumask::intersects(cpus, ffi::partly_halted())
        && !cpumask::intersects(cpus, ffi::halted())
        && ffi::state1()
    {
        for cpu in cpus.iter() {
            caps.at(ffi::cluster_id(cpu))
                .set(config::sysctl_max_freq_partial_halt().get());
        }
    } else {
        for cpu in cpus.iter() {
            // C computes this mask and does not use it.
            restrict.or_with(ffi::cluster_cpus(cpu));
            caps.at(ffi::cluster_id(cpu)).set(config::FREQ_MAX);
        }
    }
    crate::smart_freq::update_capacities();
}

/// C `halt_cpus()`, under `halt_lock`.
fn halt_cpus(halt: &mut Halt, cpus: &Static, kind: Kind, client: u32) -> i32 {
    let mut ret = 0;
    let mut start_time = 0;
    if ffi::trace_enabled() {
        start_time = ffi::clock();
    }
    ffi::trace_start(cpus, 1);
    'out: {
        // Refuse the whole request before any mask changes. The caller records no client
        // vote on failure, so a CPU halted here would have no owner to resume it.
        if let Some(cpu) = ffi::el0_32bit().first() {
            if cpus.test(cpu) {
                ret = EINVAL.to_errno();
                break 'out;
            }
        }
        // C wakes an error pointer when the drain thread did not start. Refuse a full halt
        // instead, before any mask changes, so that no CPU is halted with nothing to drain it.
        if kind == Kind::Halt && halt.drain.is_none() {
            ret = ENOMEM.to_errno();
            break 'out;
        }
        // Add the CPUs to the halt mask.
        for cpu in cpus.iter() {
            ffi::mask(kind).set(cpu);
            // Guarantee the mask is written at this time.
            ffi::wmb();
        }
        restrict_cpus_and_freq(cpus);
        // Migrate the tasks off the CPUs: signal and wake the drain thread.
        if kind == Kind::Halt {
            PENDING.lock_irqsave().or_with(cpus);
            if let Some(thread) = &halt.drain {
                thread.wake_up();
            }
        }
    }
    ffi::trace_done(cpus, start_time, 1, ret, client);
    ret
}

/// C `start_cpus()`: starts the CPUs again and kicks them to balance.
fn start_cpus(cpus: &Static, kind: Kind, client: u32) -> i32 {
    let start_time = ffi::clock();
    ffi::trace_start(cpus, 0);
    for cpu in cpus.iter() {
        // Guarantee the halt state is updated.
        ffi::wmb();
        ffi::mask(kind).clear(cpu);
        // Kick the CPU so that it can pull tasks after the mask has been cleared.
        ffi::kick(cpu);
    }
    restrict_cpus_and_freq(cpus);
    ffi::trace_done(cpus, start_time, 0, 0, client);
    0
}

/// C `update_clients()`: adds or drops the vote of `client` on `cpus`.
fn update_clients(cpus: &Cpumask, halt: bool, client: u32, kind: Kind) {
    // The votes are C `u8`: the client bits truncate to them.
    let client = client as u8;
    for cpu in cpus.iter() {
        let votes = votes(cpu, kind);
        if halt {
            votes.store(votes.load(Relaxed) | client, Relaxed);
        } else {
            votes.store(votes.load(Relaxed) & !client, Relaxed);
        }
    }
}

/// C `update_halt_cpus()`: removes the CPUs that some client already halts.
fn update_halt_cpus(cpus: &Static, kind: Kind) {
    let mut next = cpus.first();
    while let Some(cpu) = next {
        if votes(cpu, kind).load(Relaxed) != 0 {
            cpus.clear(cpu);
        }
        next = cpus.next(cpu);
    }
}

/// C `walt_halt_cpus()`; `cpus` will be modified.
fn walt_halt_cpus(cpus: &Static, client: u32, kind: Kind) -> i32 {
    let mut ret = 0;
    let mut halt = HALT.lock_irqsave();
    let mut requested = StackCpumask::new_zero();
    cpus.copy(&mut requested);
    // Remove the CPUs that are already halted.
    update_halt_cpus(cpus, kind);
    if cpus.empty() {
        update_clients(&requested, true, client, kind);
    } else {
        ret = halt_cpus(&mut halt, cpus, kind, client);
        if ret < 0 {
            ffi::debug_failure(ret, &requested);
        } else {
            update_clients(&requested, true, client, kind);
        }
    }
    drop(halt);
    ret
}

/// C `walt_start_cpus()`; `cpus` will be modified.
fn walt_start_cpus(cpus: &Static, client: u32, kind: Kind) -> i32 {
    let halt = HALT.lock_irqsave();
    let mut requested = StackCpumask::new_zero();
    cpus.copy(&mut requested);
    update_clients(&requested, false, client, kind);
    // Remove the CPUs that should still be halted.
    update_halt_cpus(cpus, kind);
    let ret = start_cpus(cpus, kind, client);
    if ret < 0 {
        ffi::debug_failure(ret, &requested);
        // Restore the votes in case of error.
        update_clients(&requested, true, client, kind);
    }
    drop(halt);
    ret
}

/// C `walt_pause_cpus()` and `walt_partial_pause_cpus()`.
pub(crate) fn pause(cpus: &Static, client: u32, kind: Kind) -> i32 {
    if boost::disabled() {
        return EAGAIN.to_errno();
    }
    walt_halt_cpus(cpus, client, kind)
}

/// C `walt_resume_cpus()` and `walt_partial_resume_cpus()`.
pub(crate) fn resume(cpus: &Static, client: u32, kind: Kind) -> i32 {
    if boost::disabled() {
        return EAGAIN.to_errno();
    }
    walt_start_cpus(cpus, client, kind)
}

/// C `cpus_halted_by_client()`: whether `client` has fully halted one of `cpus`.
pub(crate) fn halted_by(cpus: &Cpumask, client: u32) -> bool {
    cpus.iter()
        .any(|cpu| u32::from(votes(cpu, Kind::Halt).load(Relaxed)) & client != 0)
}

/// Stores a CPU of a mask into the hook's output; every CPU of the masks it comes from is
/// possible.
fn store(slot: &mut Slot, cpu: CpuId) {
    if let Some(cpu) = PossibleCpu::new(u32::from(cpu)) {
        slot.set(cpu);
    }
}

/// C `walt_halt_init()`: starts the drain thread and registers the hooks.
pub(crate) fn init() {
    // walt.c starts WALT once; a second call keeps the running thread and hooks.
    if HALT.lock_irqsave().drain.is_some() {
        return;
    }
    let thread = match KThread::new_static(c"halt_drain_rqs", &DRAIN) {
        Ok(thread) => thread,
        Err(_) => {
            ffi::thread_error();
            return;
        }
    };
    let _ = thread.set_fifo(ffi::DRAIN_PRIORITY);
    HALT.lock_irqsave().drain = Some(thread);
    ffi::register_hooks();
}

/// Picks the CPU of a timer that this CPU arms (C `get_nohz_timer_target()`), avoiding halted
/// CPUs.
#[lunar::hook(android_rvh_get_nohz_timer_target)]
pub(crate) fn get_nohz_timer_target(_data: &(), cpu: &mut Slot, done: &mut bool) {
    let mut default_cpu: c_int = -1;
    *done = true;
    let mut active_unhalted = StackCpumask::new_zero();
    active_unhalted.andnot(cpumask::active(), ffi::halted());
    // C passes this CPU.
    let Some(this_cpu) = cpu.get() else {
        return;
    };
    let this = ffi::id(this_cpu);
    if ffi::housekeeping(this) && !ffi::halted().test(this) {
        if !ffi::idle(this) {
            return;
        }
        default_cpu = cpu.raw();
    }
    // Find the first CPU halted by core control and try to avoid affecting externally halted
    // CPUs.
    if active_unhalted.weight() == 0 {
        let mut part_pause = StackCpumask::new_zero();
        let mut pause = StackCpumask::new_zero();
        let mut halt = StackCpumask::new_zero();
        part_pause.and(cpumask::active(), ffi::claims(true));
        pause.and(cpumask::active(), ffi::claims(false));
        halt.and(cpumask::active(), ffi::halted());
        let tmp: &Cpumask = if part_pause.weight() != 0 {
            &part_pause
        } else if pause.weight() != 0 {
            &pause
        } else {
            &halt
        };
        for i in tmp.iter() {
            if cpu.raw() == i32::from(i) && tmp.weight() > 1 {
                continue;
            }
            store(cpu, i);
            return;
        }
    }
    let guard = rcu::read_lock();
    let housekeeping = ffi::housekeeping_mask();
    'unlock: {
        for sd in sched::domains(this_cpu, &guard) {
            for i in sd.span().iter().filter(|&i| housekeeping.test(i)) {
                if cpu.raw() == i32::from(i) {
                    continue;
                }
                if !ffi::idle(i) && !ffi::halted().test(i) {
                    store(cpu, i);
                    break 'unlock;
                }
            }
        }
        if default_cpu == -1 {
            for i in active_unhalted.iter().filter(|&i| housekeeping.test(i)) {
                if cpu.raw() == i32::from(i) {
                    continue;
                }
                if !ffi::idle(i) {
                    store(cpu, i);
                    break 'unlock;
                }
            }
            // Choose any active unhalted CPU.
            let Some(any) = active_unhalted.first() else {
                break 'unlock;
            };
            default_cpu = i32::from(any);
        }
        if let Some(target) = PossibleCpu::new(default_cpu as u32) {
            cpu.set(target);
        }
    }
    drop(guard);
}

/// Disallows halted CPUs as the destination of an affinity change.
///
/// May be called while migration is disabled for the task. For a per-CPU kthread it must not
/// return an invalid CPU on purpose; for other tasks it may (the destination is rejected). It
/// must not change the CPU of a 32-bit task in execve.
#[lunar::hook(android_rvh_set_cpus_allowed_by_task)]
pub(crate) fn set_cpus_allowed_by_task(
    _data: &(),
    valid: &Cpumask,
    new_mask: &Cpumask,
    task: &Task,
    dest_cpu: &mut c_uint,
) {
    if boost::disabled() {
        return;
    }
    // Kthreads change affinity whatever the halt state of the destination.
    if ffi::kthread(task) {
        return;
    }
    if halted(i64::from(*dest_cpu)) && !ffi::migration_disabled(task) {
        let mut allowed = StackCpumask::new_zero();
        if ffi::compat_execve(task) {
            return;
        }
        // Remove the halted CPUs from the valid mask, locally.
        allowed.andnot(valid, ffi::halted());
        allowed.and_with(new_mask);
        // Leave the destination alone when there is no CPU to choose from.
        if !allowed.empty() {
            *dest_cpu = ffi::any_and_distribute(&allowed, new_mask);
        }
    }
}

/// Disallows halted CPUs as targets of the realtime push IRQ work.
#[lunar::hook(android_rvh_rto_next_cpu)]
pub(crate) fn rto_next_cpu(_data: &(), rto_cpu: c_int, rto_mask: &Cpumask, cpu: &mut c_int) {
    let mut allowed = StackCpumask::new_zero();
    if boost::disabled() {
        return;
    }
    if halted(i64::from(*cpu)) {
        // Remove the halted CPUs from the valid mask, locally.
        allowed.andnot(rto_mask, ffi::halted());
        *cpu = ffi::next(rto_cpu, &allowed);
    }
}

/// Disallows halted CPUs; not called while migration is disabled for the task.
#[lunar::hook(android_rvh_is_cpu_allowed)]
pub(crate) fn is_cpu_allowed(_data: &(), task: &Task, cpu: c_int, allowed: &mut bool) {
    if boost::disabled() {
        return;
    }
    if halted(i64::from(cpu)) {
        let mut cpus_allowed = StackCpumask::new_zero();
        // Reject any halted CPU by default.
        *allowed = false;
        if ffi::compat_execve(task) {
            // A 32-bit task in execve: allow this CPU.
            *allowed = true;
            return;
        }
        // For CFS threads the active CPUs of the affinity are allowed, halted ones are not.
        cpus_allowed.and(cpumask::active(), task.cpus_ptr());
        cpus_allowed.andnot_with(ffi::halted());
        if !ffi::kthread(task) {
            if cpus_allowed.empty() {
                // Every affine CPU is inactive or halted: allow this CPU for user threads.
                *allowed = true;
            }
            return;
        }
        // For kthreads, dying CPUs are not allowed.
        cpus_allowed.andnot_with(ffi::dying());
        if cpus_allowed.empty() {
            // Every affine CPU is inactive, halted or dying: allow this CPU for kthreads.
            *allowed = true;
        }
    }
}

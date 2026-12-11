// SPDX-License-Identifier: GPL-2.0-only

//! Moves the heaviest fair task off storage interrupt CPUs while storage boost is on.
#![deny(unsafe_code)]
use core::sync::atomic::{
    AtomicU64,
    Ordering::Relaxed, //
};
use lunar::{
    cpu::PossibleCpu,
    cpumask::{
        Cpumask,
        StackCpumask, //
    },
    sched::Rq, //
};

use crate::ffi::{
    self,
    lb::{
        self as storage_lb,
        Candidate,
        Cpu,
        Migration,
        State, //
    }, //
};

const BALANCE_INTERVAL_NS: u64 = 3_000_000;

/// The task budget of one scan of the source runqueue.
const VISIT_LIMIT: u32 = 10;

/// When the next balance may run (C `static u64 next_balance_time_nsec`); only the tick of CPU 0
/// touches it, under `walt_lb_migration_lock`.
static NEXT_BALANCE: AtomicU64 = AtomicU64::new(0);

fn ignored(cpu: Cpu, avoid: &Cpumask) -> bool {
    // CPUs going away, halted, with heavy interrupt load, already balancing or migrating, or
    // already chosen in this round.
    !cpu.active()
        || cpu.halted()
        || cpu.high_irqload()
        || cpu.reserved()
        || cpu.active_balance()
        || avoid.test(cpu.id())
}

/// The least loaded storage CPU other than `src` that can take a task (C `best_cpu`, -1 for
/// none).
fn least_util_cpu(src: Cpu, avoid: &Cpumask, src_util: usize) -> Option<Cpu> {
    let _ = src_util;
    let mut best = None;
    let mut min_util = usize::MAX;
    for id in storage_lb::storage_boost_cpus() {
        let Some(cpu) = PossibleCpu::new(id.as_u32()).map(Cpu::new) else {
            continue;
        };
        if cpu.id() == src.id() || ignored(cpu, avoid) {
            continue;
        }
        let util = cpu.util();
        if util < min_util {
            best = Some(cpu);
            min_util = util;
        }
    }
    best
}

/// The heaviest of the first candidates.
fn heaviest<'r>(tasks: &mut dyn Iterator<Item = Candidate<'r>>) -> Option<Candidate<'r>> {
    let mut visited = 0u32;
    let mut max_util = 0;
    let mut target = None;
    for task in tasks {
        visited += 1;
        // Storage tasks are generally heavy (above 700); small ones lose here.
        let util = storage_lb::util(&task);
        if util > max_util {
            max_util = util;
            target = Some(task);
        }
        if visited > VISIT_LIMIT {
            break;
        }
    }
    target
}

fn move_task(src: Cpu, dst: Cpu, avoid: &mut Cpumask) -> bool {
    let Ok(target) = src.lock().pick(dst, heaviest) else {
        return false;
    };
    match target.state() {
        State::Running(target) => {
            let Ok((src_rq, push)) = target.push() else {
                return false;
            };
            dst.mark_reserved();
            drop(src_rq);
            if !push.stop() {
                dst.clear_reserved();
                return false;
            }
            avoid.set(dst.id());
            dst.wake_if_idle();
        }
        State::Queued(target) => {
            avoid.set(dst.id());
            let _ = target.move_to();
        }
    }
    true
}

fn migrate_high_irq_cpus(avoid: &mut Cpumask) -> bool {
    let mut done = false;
    for cpu in ffi::possible_cpus().map(Cpu::new) {
        // Only from storage interrupt CPUs, and not from one already balancing.
        if !storage_lb::high_irq_cpus().test(cpu.id()) || cpu.reserved() || cpu.active_balance() {
            continue;
        }
        let util = cpu.util();
        if let Some(dst) = least_util_cpu(cpu, avoid, util) {
            done |= move_task(cpu, dst, avoid);
        }
    }
    done
}

/// C `move_storage_load()`, from the tick of CPU 0 under `walt_lb_migration_lock`.
pub(crate) fn move_storage_load(rq: &Rq, migration: &Migration<'_>) -> bool {
    let _ = migration;
    let clock = Cpu::of_rq(rq).clock();
    if clock < NEXT_BALANCE.load(Relaxed) {
        return false;
    }
    NEXT_BALANCE.store(clock.wrapping_add(BALANCE_INTERVAL_NS), Relaxed);
    let mut avoid = StackCpumask::new_zero();
    migrate_high_irq_cpus(&mut avoid)
}

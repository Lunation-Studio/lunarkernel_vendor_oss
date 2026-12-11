// SPDX-License-Identifier: GPL-2.0

//! Smallest module on the `lunar` crate.
//!
//! At load time it takes and drops an RCU read guard, completes a [`Completion`] and waits for
//! it (which returns at once), then prints `lunar_sync: rcu ok, completion ok`. It then counts on
//! its own CPU's copy of a per-CPU variable and checks the copies of every possible CPU, takes
//! the raw spinlocks of a static and of a per-CPU variable in each mode, and enables and
//! disables two static keys, checking both branches of each key after every change, and prints
//! `lunar_sync: per_cpu ok, raw_spin ok, static_key ok`.
//!
//! It then publishes and reads an [`rcu::Ptr`], installs a CPU hotplug state, runs functions
//! with the CPU stopper and calls its own atomic notifier chain, and prints
//! `lunar_sync: cpuhp ok, stop ok, notifier ok`. Then it reads a runqueue without and with its
//! lock, walks its fair tasks, takes two runqueue locks at once and its own task's runqueue lock,
//! and prints `lunar_sync: rq ok, double_lock ok, task rq_lock ok`. Last it walks its CPU's
//! scheduling domains, reads its runqueue's root domain and CPU 0's energy model (logging that
//! there is none in a guest without one), printing each level and the top performance state,
//! then `lunar_sync: domains ok, em ok`. A failed check fails the load with `EINVAL`.
//! It also emits the sample trace events of `trace.rs`.

use core::sync::atomic::{
    AtomicU32,
    AtomicU64,
    Ordering::Relaxed, //
};
use lunar::cpu::PossibleCpu;
use lunar::prelude::*;
use lunar::{
    cpu,
    cpumask::{
        CpuId,
        Cpumask, //
    },
    notifier::{
        AtomicNotifier,
        AtomicObserver, //
    },
    sched::{
        self,
        Rq, //
    },
    sync::{
        rcu,
        Completion,
        PreemptGuard,
        RawSpin, //
    },
    task::{
        Class,
        OnRq, //
    }, //
};

mod trace;

/// Hotplug states declared where `None` and `Some` name other items: `cpuhp!` must still pass
/// lunar's own callbacks, so this module stops compiling if it ever picks up these.
mod shadow {
    use lunar::prelude::*;

    #[expect(
        dead_code,
        non_upper_case_globals,
        reason = "shadows the prelude for cpuhp!"
    )]
    const None: u8 = 0;

    #[expect(
        dead_code,
        non_upper_case_globals,
        reason = "shadows the prelude for cpuhp!"
    )]
    const Some: u8 = 0;

    lunar::cpuhp! {
        ONLINE_ONLY {
            name: c"lunar/sync:online-only",
            online: online,
        },
        OFFLINE_ONLY {
            name: c"lunar/sync:offline-only",
            offline: offline,
        },
    }

    pub(super) fn states() -> [&'static lunar::cpuhp::State; 2] {
        [&ONLINE_ONLY, &OFFLINE_ONLY]
    }

    fn online(_cpu: u32) -> Result {
        Ok(())
    }

    fn offline(_cpu: u32) {}
}

lunar::module! {
    type: SyncTest,
    name: "lunar_sync",
    description: "Smallest Rust module on the lunar crate",
}

struct Counter;

impl AtomicObserver<u32> for Counter {
    fn notify(&self, val: c_ulong, data: &mut u32) -> Result {
        if val == 1 {
            return Err(EPERM);
        }
        *data += 1;
        CALLS.fetch_add(1, Relaxed);
        Ok(())
    }
}

#[derive(lunar::cpu::Plain)]
struct Samples {
    count: u64,
    last: u64,
}

impl Samples {
    const fn new() -> Self {
        Self { count: 0, last: 0 }
    }
}

static TABLE: [u32; 2] = [1, 2];
static CUR: rcu::Ptr<u32> = rcu::Ptr::null();
static WORK: cpu::StopWork = cpu::StopWork::new();
static ONLINE: AtomicU32 = AtomicU32::new(0);
static STOPS: AtomicU32 = AtomicU32::new(0);
static CALLS: AtomicU32 = AtomicU32::new(0);
static TOTAL: RawSpin<u64> = RawSpin::new(c"lunar_sync_total", 0);

lunar::per_cpu! {
    HITS {
        type: AtomicU64,
        init: AtomicU64::new(0),
    },
    SAMPLES {
        type: RawSpin<Samples>,
        init: RawSpin::new(c"lunar_sync_samples", Samples::new()),
    },
    ZEROED {
        type: u64,
    },
}

lunar::static_key! {
    OFF {
        default: false,
    },
    ON {
        default: true,
    },
}

lunar::cpuhp! {
    STATE {
        name: c"lunar/sync:online",
        online: sync_online,
        offline: sync_offline,
    },
}

lunar::atomic_notifier_head!(lunar_sync_chain: u32);

fn sync_online(_cpu: u32) -> Result {
    ONLINE.fetch_add(1, Relaxed);
    Ok(())
}

fn sync_offline(_cpu: u32) {
    ONLINE.fetch_sub(1, Relaxed);
}

fn stopped() {
    STOPS.fetch_add(1, Relaxed);
}

fn check_rcu() -> Result {
    CUR.publish(&TABLE[1]);
    let guard = rcu::read_lock();
    check(CUR.read(&guard) == Some(&2), "rcu read")?;
    drop(guard);
    let preempt = PreemptGuard::new();
    check(CUR.read_sched(&preempt) == Some(&2), "rcu read_sched")?;
    drop(preempt);
    let total = TOTAL.lock();
    check(CUR.read_sched(&total) == Some(&2), "rcu read_sched raw")?;
    drop(total);
    CUR.clear();
    rcu::synchronize();
    rcu::barrier();
    check(CUR.is_null(), "rcu clear")
}

fn check_stop() -> Result {
    cpu::stop_machine(None, &|| {
        STOPS.fetch_add(1, Relaxed);
        Ok(())
    })?;
    check(STOPS.load(Relaxed) == 1, "stop_machine")?;
    check(cpu::stop_one(0, &|| Err(EAGAIN)) == Err(EAGAIN), "stop_one")?;
    cpu::stop_one_nowait(0, &WORK, stopped)?;
    WORK.flush()?;
    check(
        STOPS.load(Relaxed) == 2 && !WORK.is_pending(),
        "stop_one_nowait",
    )?;
    // The first request bound the work to CPU 0.
    check(
        cpu::stop_one_nowait(1, &WORK, stopped) == Err(EINVAL),
        "stop work bound",
    )
}

fn check_notifier() -> Result<AtomicNotifier<Counter, u32>> {
    check(lunar_sync_chain.is_empty(), "notifier empty")?;
    let registration = lunar_sync_chain.register(Counter)?;
    let mut data = 0u32;
    lunar_sync_chain.call(0, &mut data)?;
    check(
        lunar_sync_chain.call(1, &mut data) == Err(EPERM),
        "notifier error",
    )?;
    check(CALLS.load(Relaxed) == 1 && data == 1, "notifier calls")?;
    Ok(registration)
}

fn check(ok: bool, what: &str) -> Result {
    if ok {
        Ok(())
    } else {
        pr_err!("{what} failed\n");
        Err(EINVAL)
    }
}

/// Checks results collected under a runqueue lock, after the guard is gone: printk may wake a
/// task, which takes runqueue locks.
fn checks(results: &[(bool, &str)]) -> Result {
    for &(ok, what) in results {
        check(ok, what)?;
    }
    Ok(())
}

/// Walks this CPU's scheduling domains and reads CPU 0's energy model, if it has one.
fn topology() -> Result {
    let guard = rcu::read_lock();
    let pin = PreemptGuard::new();
    let cpu = cpu::this(&pin);
    let mut below = None;
    for sd in sched::domains(cpu, &guard) {
        // Degenerate levels are left out, so the levels rise but may skip.
        check(
            below.map_or(true, |level| sd.level() > level),
            "domain level",
        )?;
        check(has(sd.span(), cpu), "domain span")?;
        pr_info!(
            "domain {}: {} cpus, flags {:#x}\n",
            sd.level(),
            sd.span().weight(),
            sd.flags().bits()
        );
        below = Some(sd.level());
    }
    drop(pin);
    let (span_ok, cpus, overloaded, overutilized) = {
        let locked = Rq::of(cpu).lock();
        let rd = locked.rd();
        (
            has(rd.span(), cpu),
            rd.span().weight(),
            rd.overloaded(),
            rd.overutilized(),
        )
    };
    check(span_ok, "root domain span")?;
    pr_info!(
        "root domain: {} cpus, overloaded {}, overutilized {}\n",
        cpus,
        overloaded,
        overutilized
    );
    em(&guard)
}

fn has(mask: &Cpumask, cpu: PossibleCpu) -> bool {
    CpuId::from_u32(cpu.id()).is_some_and(|id| mask.test(id))
}

#[cfg(CONFIG_ENERGY_MODEL)]
fn em(guard: &rcu::Guard) -> Result {
    let cpu = PossibleCpu::new(0).ok_or(EINVAL)?;
    let Some(pd) = lunar::em::Pd::of(cpu) else {
        pr_info!("no energy model for cpu 0\n");
        return Ok(());
    };
    check(has(pd.span(), cpu), "em span")?;
    let states = pd.states(guard);
    let rising = states
        .windows(2)
        .all(|pair| pair[0].performance() < pair[1].performance());
    check(rising, "em states")?;
    if let Some(top) = states.last() {
        pr_info!(
            "em: {} states, top {} kHz, {} uW, cost {}\n",
            states.len(),
            top.frequency(),
            top.power(),
            top.cost()
        );
    }
    Ok(())
}

#[cfg(not(CONFIG_ENERGY_MODEL))]
fn em(_guard: &rcu::Guard) -> Result {
    pr_info!("no energy model support\n");
    Ok(())
}

fn possible() -> impl Iterator<Item = PossibleCpu> {
    lunar::cpu::possible_cpus().filter_map(PossibleCpu::new)
}

fn per_cpu() -> Result {
    let before: u64 = possible().map(|cpu| HITS.on(cpu).load(Relaxed)).sum();
    {
        let pin = PreemptGuard::new();
        HITS.this(&pin).fetch_add(1, Relaxed);
    }
    let after: u64 = possible().map(|cpu| HITS.on(cpu).load(Relaxed)).sum();
    check(after == before + 1, "per_cpu count")?;
    check(possible().all(|cpu| *ZEROED.on(cpu) == 0), "per_cpu zeroed")
}

fn raw_spin() -> Result {
    {
        let mut total = TOTAL.lock_irqsave();
        {
            // The held lock pins the task, so this() finds this CPU's copy.
            let mut samples = SAMPLES.this(&total).lock();
            samples.count += 1;
            samples.last = *total;
        }
        *total += 1;
    }
    {
        let mut total = TOTAL.lock_irq();
        *total += 1;
    }
    let held = TOTAL.lock();
    check(TOTAL.try_lock().is_none(), "raw_spin try_lock while held")?;
    drop(held);
    let total = TOTAL.try_lock().map(|total| *total);
    check(total == Some(2), "raw_spin total")?;
    let count: u64 = possible().map(|cpu| SAMPLES.on(cpu).lock().count).sum();
    check(count == 1, "raw_spin per_cpu count")?;
    // The sample was taken when the total was still 0.
    check(
        possible().all(|cpu| SAMPLES.on(cpu).lock().last == 0),
        "raw_spin per_cpu last",
    )
}

fn rq() -> Result {
    let cpu = {
        let pin = PreemptGuard::new();
        cpu::this(&pin)
    };
    let rq = Rq::of(cpu);
    check(rq.cpu() == cpu.id(), "rq cpu")?;
    check(rq.capacity() > 0, "rq capacity")?;
    pr_info!(
        "cpu {} nr_running {} cfs {} rt {}\n",
        rq.cpu(),
        rq.nr_running(),
        rq.cfs_nr_running(),
        rq.rt_nr_running()
    );
    {
        let rcu = rcu::read_lock();
        // A snapshot: the task may have stopped running since.
        pr_info!("curr {}\n", rq.curr(&rcu).pid());
    }
    let results = {
        let locked = rq.lock();
        locked.update_clock();
        let clock = locked.clock();
        let queued = locked.cfs_tasks().count();
        // The lock keeps every queued task on this runqueue and in the fair class.
        let queued_here = locked
            .cfs_tasks()
            .all(|p| p.class() == Class::Fair && p.cpu() == cpu.id() && p.on_rq() != OnRq::No);
        [
            (clock > 0 && locked.clock_task() <= clock, "rq clock"),
            (locked.curr().cpu() == cpu.id(), "rq curr locked"),
            (
                locked.cfs_tasks().rev().count() == queued,
                "rq cfs_tasks rev",
            ),
            (queued_here, "rq cfs_tasks"),
        ]
    };
    checks(&results)
}

fn double_lock() -> Result {
    let first = possible().next().ok_or(EINVAL)?;
    let last = possible().last().ok_or(EINVAL)?;
    let pair = {
        let locked = Rq::double_lock(Rq::of(first), Rq::of(last));
        let (a, b) = locked.rqs();
        // The guard keeps interrupts off and the locks held, so it pins this task.
        let _ = cpu::this(&locked);
        a.cpu() == first.id() && b.cpu() == last.id()
    };
    check(pair, "double_lock")?;
    // The same runqueue twice is locked once, as in C.
    let same = {
        let locked = Rq::double_lock(Rq::of(first), Rq::of(first));
        let (a, b) = locked.rqs();
        a.cpu() == b.cpu()
    };
    check(same, "double_lock same")
}

fn task_rq_lock() -> Result {
    let me = current();
    let (results, class, wake_cpu) = {
        let rq = me.rq_lock();
        rq.update_clock();
        let class = me.class();
        // A running task is its runqueue's curr, queued on it, and cannot move while locked.
        let results = [
            (core::ptr::eq(rq.curr(), &*me), "task rq curr"),
            (me.on_rq() == OnRq::Queued, "task on_rq"),
            (
                me.cpu() == rq.cpu() && cpu::this(&rq).id() == rq.cpu(),
                "task cpu",
            ),
            (!me.in_iowait(), "task in_iowait"),
            // cpus_ptr is the stored affinity, or one CPU while migration is disabled.
            (
                me.cpus_ptr().weight() <= me.nr_cpus_allowed(),
                "task nr_cpus_allowed",
            ),
            (rq.clock() > 0, "task rq clock"),
            (
                class != Class::Fair || rq.cfs_tasks().any(|p| p == &*me),
                "task in cfs_tasks",
            ),
        ];
        (results, class, me.wake_cpu())
    };
    // Not under the runqueue lock: printk may wake a task.
    checks(&results)?;
    pr_info!("class {:?} wake_cpu {}\n", class, wake_cpu);
    Ok(())
}

/// Both branches of both keys: `off` and `on` are what `OFF` and `ON` hold now.
fn branches(off: bool, on: bool) -> Result {
    check(OFF.enabled() == off, "static_key OFF.enabled")?;
    check(OFF.likely() == off, "static_key OFF.likely")?;
    check(OFF.unlikely() == off, "static_key OFF.unlikely")?;
    check(ON.enabled() == on, "static_key ON.enabled")?;
    check(ON.likely() == on, "static_key ON.likely")?;
    check(ON.unlikely() == on, "static_key ON.unlikely")
}

fn static_key() -> Result {
    branches(false, true)?;
    OFF.enable();
    ON.disable();
    branches(true, false)?;
    OFF.disable();
    ON.enable();
    branches(false, true)
}

struct SyncTest {
    _done: Pin<KBox<Completion>>,
    _state: lunar::cpuhp::Registration,
    _listener: AtomicNotifier<Counter, u32>,
}

impl lunar::Module for SyncTest {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        {
            let _guard = rcu::read_lock();
        }

        let done = lunar::sync::completion()?;
        done.complete_all();
        done.wait_for_completion();

        trace::emit();

        pr_info!("rcu ok, completion ok\n");

        per_cpu()?;
        raw_spin()?;
        static_key()?;
        pr_info!("per_cpu ok, raw_spin ok, static_key ok\n");

        check_rcu()?;
        let _: [&lunar::cpuhp::State; 2] = shadow::states();
        let state = STATE.register()?;
        check(ONLINE.load(Relaxed) > 0, "cpuhp online")?;
        check_stop()?;
        let listener = check_notifier()?;

        pr_info!("cpuhp ok, stop ok, notifier ok\n");

        rq()?;
        double_lock()?;
        task_rq_lock()?;
        pr_info!("rq ok, double_lock ok, task rq_lock ok\n");

        topology()?;
        pr_info!("domains ok, em ok\n");
        Ok(SyncTest {
            _done: done,
            _state: state,
            _listener: listener,
        })
    }
}

impl Drop for SyncTest {
    fn drop(&mut self) {
        pr_info!("unloaded\n");
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Test fixture for the extension areas, built into the kernel.
//!
//! Every task gets a check word at fork: the address of its own area mixed with a constant, so a
//! word that some other code overwrote, or that belongs to another task, does not match. The word
//! is verified when the task is freed. Every task also owns a heap value, published at fork and
//! taken back and dropped when the task is freed; a value that is missing at free must be one
//! whose allocation failed at fork. At fork a failing initializer must publish nothing, and a
//! candidate that loses to a value published meanwhile must be dropped and the winner returned
//! (`owned_lost`). Processes count their forks and execs, CPUs count reads.
//! `/proc/lunar_ext_test` reports the counters, one `name value` per line; a test passes when the
//! `*_dirty` and `*_bad` lines are 0, `current_ok` and `current_owned_ok` are 1, `owned_lost` and
//! `owned_taken` (values taken back in a final free) are above 0 once tasks were forked and
//! freed, `owned_drops` is at least `owned_lost` plus `owned_taken`, and `owned_missing` is at
//! most `owned_nomem`.

#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicU32,
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::procfs::{
    self,
    ProcFile,
    Root, //
};

lunar::module! {
    type: ExtTest,
    name: "lunar_ext_builtin",
    description: "Extension area test, built in",
}

const MAGIC: u64 = 0x4c55_4e41_5245_5854;

/// Counters of the whole test.
struct Stats {
    task_forks: AtomicU64,
    task_execs: AtomicU64,
    task_frees: AtomicU64,
    task_dirty: AtomicU64,
    task_bad: AtomicU64,
    signal_forks: AtomicU64,
    signal_execs: AtomicU64,
    signal_frees: AtomicU64,
    signal_dirty: AtomicU64,
    owned_published: AtomicU64,
    owned_nomem: AtomicU64,
    owned_lost: AtomicU64,
    owned_taken: AtomicU64,
    owned_drops: AtomicU64,
    owned_missing: AtomicU64,
    owned_bad: AtomicU64,
}

/// The heap value of a task: the address of the task's area, which it checks when it is dropped.
struct Value {
    area: usize,
}

impl Value {
    fn new(area: &TaskMark) -> impl PinInit<Self, Error> {
        bump(&STATS.owned_published);
        let area = area.address();
        try_init!(Self { area })
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        bump(&STATS.owned_drops);
    }
}

impl TaskMark {
    fn address(&self) -> usize {
        self as *const Self as usize
    }

    fn expected(&self) -> u64 {
        (self.address() as u64) ^ MAGIC
    }

    fn on_fork(child: &Self, _parent: &Self, _clone_flags: u64) {
        if child.word.load(Ordering::Relaxed) != 0
            || child.execs.load(Ordering::Relaxed) != 0
            || child.value.get().is_some()
        {
            bump(&STATS.task_dirty);
        }
        child.word.store(child.expected(), Ordering::Relaxed);
        // A failing initializer publishes nothing.
        let failed = child.value.get_or_publish(GFP_ATOMIC, || {
            try_init!(Value {
                area: Err::<usize, Error>(EINVAL)?,
            })
        });
        if failed.is_ok() || child.value.get().is_some() {
            bump(&STATS.owned_bad);
        }
        // Publish from inside the initializer, as another CPU could: the inner value wins, and the
        // outer candidate is dropped.
        let mut inner = None;
        let outer = child.value.get_or_publish(GFP_ATOMIC, || {
            inner = child
                .value
                .get_or_publish(GFP_ATOMIC, || Value::new(child))
                .ok()
                .map(|value| value as *const Value);
            Value::new(child)
        });
        match (inner, outer.map(|value| value as *const Value)) {
            (Some(winner), Ok(value)) if value == winner => bump(&STATS.owned_lost),
            (None, Ok(_)) => (),
            (None, Err(_)) => bump(&STATS.owned_nomem),
            _ => bump(&STATS.owned_bad),
        }
        bump(&STATS.task_forks);
    }

    fn on_exec(this: &Self) {
        this.execs.fetch_add(1, Ordering::Relaxed);
        bump(&STATS.task_execs);
    }

    /// # Safety
    ///
    /// Only for the task's final free, where lunar calls it.
    #[expect(
        unsafe_code,
        reason = "lunar's free callback is the final free that take_final needs"
    )]
    unsafe fn on_free(this: &Self) {
        if this.word.load(Ordering::Relaxed) != this.expected() {
            bump(&STATS.task_bad);
        }
        // SAFETY: the caller runs this in free_task() of the task, before it is released.
        match unsafe { this.value.take_final() } {
            Some(value) if value.area == this.address() => {
                bump(&STATS.owned_taken);
                drop(value);
            }
            Some(value) => {
                bump(&STATS.owned_bad);
                drop(value);
            }
            None => bump(&STATS.owned_missing),
        }
        // A second take finds the field empty.
        // SAFETY: as above.
        if unsafe { this.value.take_final() }.is_some() {
            bump(&STATS.owned_bad);
        }
        bump(&STATS.task_frees);
    }
}

impl ProcMark {
    fn on_fork(child: &Self, _parent: &Self, _clone_flags: u64) {
        if child.execs.load(Ordering::Relaxed) != 0 || child.forked.load(Ordering::Relaxed) != 0 {
            bump(&STATS.signal_dirty);
        }
        child.forked.store(1, Ordering::Relaxed);
        bump(&STATS.signal_forks);
    }

    fn on_exec(this: &Self) {
        this.execs.fetch_add(1, Ordering::Relaxed);
        bump(&STATS.signal_execs);
    }

    fn on_free(_this: &Self) {
        bump(&STATS.signal_frees);
    }
}

struct Report;

impl ProcFile for Report {
    fn show(&self, seq: &procfs::SeqFile) -> Result {
        let current = lunar::task::current();
        let me = TaskMark::of_current(&current);
        let me_ok = u64::from(me.word.load(Ordering::Relaxed) == me.expected());
        // The reader was forked, so it owns a value already: publishing again must return that
        // value without building a new one.
        let owned = TaskMark::owned(&current).map(|value| value as *const Value);
        let mut built = false;
        let again = TaskMark::get_or_publish(&current, GFP_KERNEL, || {
            built = true;
            Value::new(me)
        })
        .ok()
        .map(|value| value as *const Value);
        let owned_ok = u64::from(
            owned.is_some()
                && owned == again
                && !built
                && TaskMark::owned(&current).is_some_and(|value| value.area == me.address()),
        );
        let cpu = lunar::cpu::possible_cpus().next().unwrap_or(0);
        let reads =
            CpuMark::of_cpu(cpu).map_or(0, |mark| mark.reads.fetch_add(1, Ordering::Relaxed) + 1);
        let rq_missing = u64::from(CpuMark::of_cpu(u32::MAX).is_some());
        for (name, counter) in [
            ("task_forks", &STATS.task_forks),
            ("task_execs", &STATS.task_execs),
            ("task_frees", &STATS.task_frees),
            ("task_dirty", &STATS.task_dirty),
            ("task_bad", &STATS.task_bad),
            ("signal_forks", &STATS.signal_forks),
            ("signal_execs", &STATS.signal_execs),
            ("signal_frees", &STATS.signal_frees),
            ("signal_dirty", &STATS.signal_dirty),
            ("owned_published", &STATS.owned_published),
            ("owned_nomem", &STATS.owned_nomem),
            ("owned_lost", &STATS.owned_lost),
            ("owned_taken", &STATS.owned_taken),
            ("owned_drops", &STATS.owned_drops),
            ("owned_missing", &STATS.owned_missing),
            ("owned_bad", &STATS.owned_bad),
        ] {
            procfs::seq_print!(seq, "{} {}\n", name, counter.load(Ordering::Relaxed));
        }
        procfs::seq_print!(seq, "current_ok {}\n", me_ok);
        procfs::seq_print!(seq, "current_owned_ok {}\n", owned_ok);
        procfs::seq_print!(seq, "current_execs {}\n", me.execs.load(Ordering::Relaxed));
        procfs::seq_print!(seq, "rq_reads {}\n", reads);
        procfs::seq_print!(seq, "rq_bad_cpu {}\n", rq_missing);
        Ok(())
    }
}

static STATS: Stats = Stats {
    task_forks: AtomicU64::new(0),
    task_execs: AtomicU64::new(0),
    task_frees: AtomicU64::new(0),
    task_dirty: AtomicU64::new(0),
    task_bad: AtomicU64::new(0),
    signal_forks: AtomicU64::new(0),
    signal_execs: AtomicU64::new(0),
    signal_frees: AtomicU64::new(0),
    signal_dirty: AtomicU64::new(0),
    owned_published: AtomicU64::new(0),
    owned_nomem: AtomicU64::new(0),
    owned_lost: AtomicU64::new(0),
    owned_taken: AtomicU64::new(0),
    owned_drops: AtomicU64::new(0),
    owned_missing: AtomicU64::new(0),
    owned_bad: AtomicU64::new(0),
};

lunar_core::task_ext! {
    /// The check word of a task, the number of execs it went through and its heap value.
    struct TaskMark {
        owned value: Value,
        word: AtomicU64,
        execs: AtomicU32,
    }
    fork: TaskMark::on_fork,
    exec: TaskMark::on_exec,
    free: TaskMark::on_free,
}

lunar_core::signal_ext! {
    /// Execs of a process.
    struct ProcMark {
        execs: AtomicU32,
        forked: AtomicU32,
    }
    fork: ProcMark::on_fork,
    exec: ProcMark::on_exec,
    free: ProcMark::on_free,
}

lunar_core::rq_ext! {
    /// Reads of the proc file on each CPU.
    struct CpuMark {
        reads: AtomicU64,
    }
}

static REPORT: Report = Report;

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

lunar::proc! {
    PROC_NODES {
        lunar_ext_test {
            file: Report,
            data: &REPORT,
            perm: read_only,
        },
    },
}

struct ExtTest {
    _proc: Root,
}

impl Module for ExtTest {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let proc = PROC_NODES.register()?;
        Ok(ExtTest { _proc: proc })
    }
}

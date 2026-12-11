// SPDX-License-Identifier: GPL-2.0-only

//! A small model checker for the engine's protocols.
//!
//! [`explore`] runs the threads of a test one at a time and switches between them only at
//! operations on the model atomics below (and at [`point`] calls of the fake kernel side). It
//! tries every schedule with at most `bound` preemptions (a switch away from a thread that could
//! go on), depth first, replaying a prefix of choices each run. A thread that waits for a lock
//! calls [`spin`]: it hands over to another thread without counting a preemption and is blocked
//! until another thread writes a model atomic. When every thread left is blocked, the run fails.
//!
//! The model is sequentially consistent: it finds interleaving bugs, not missing barriers. The
//! engine's counters are plain atomics, so a counter update is never split by a switch.
//! Outside [`explore`] the atomics behave like plain atomics.

use std::cell::RefCell;
use std::panic::{
    self,
    AssertUnwindSafe, //
};
use std::sync::atomic::{
    AtomicU32 as StdU32,
    AtomicU64 as StdU64,
    Ordering::{
        self,
        SeqCst, //
    }, //
};
use std::sync::{
    Arc,
    Condvar,
    Mutex, //
};
use std::thread;

/// Runs after which an exploration gives up as too big.
const RUN_LIMIT: usize = 500_000;

thread_local! {
    static CURRENT: RefCell<Option<(Arc<Run>, usize)>> = const { RefCell::new(None) };
}

/// The threads of one test, sharing a state built for each run.
pub(crate) type Body<S> = Box<dyn Fn(&S) + Send + Sync>;

/// Defines a model atomic over a std atomic: every operation is a scheduling point.
macro_rules! model_atomic {
    ($name:ident, $std:ident, $int:ty) => {
        pub(crate) struct $name($std);

        #[allow(dead_code, reason = "each test build uses a different subset")]
        impl $name {
            pub(crate) const fn new(value: $int) -> $name {
                $name($std::new(value))
            }

            pub(crate) fn load(&self, _: Ordering) -> $int {
                point();
                self.0.load(SeqCst)
            }

            pub(crate) fn store(&self, value: $int, _: Ordering) {
                point();
                self.0.store(value, SeqCst);
                wrote();
            }

            pub(crate) fn swap(&self, value: $int, _: Ordering) -> $int {
                point();
                let old = self.0.swap(value, SeqCst);
                wrote();
                old
            }

            pub(crate) fn compare_exchange(
                &self,
                old: $int,
                new: $int,
                _: Ordering,
                _: Ordering,
            ) -> Result<$int, $int> {
                point();
                let result = self.0.compare_exchange(old, new, SeqCst, SeqCst);
                if result.is_ok() {
                    wrote();
                }
                result
            }

            pub(crate) fn compare_exchange_weak(
                &self,
                old: $int,
                new: $int,
                success: Ordering,
                failure: Ordering,
            ) -> Result<$int, $int> {
                self.compare_exchange(old, new, success, failure)
            }

            pub(crate) fn fetch_add(&self, value: $int, _: Ordering) -> $int {
                point();
                let old = self.0.fetch_add(value, SeqCst);
                wrote();
                old
            }

            pub(crate) fn fetch_sub(&self, value: $int, _: Ordering) -> $int {
                point();
                let old = self.0.fetch_sub(value, SeqCst);
                wrote();
                old
            }

            pub(crate) fn fetch_or(&self, value: $int, _: Ordering) -> $int {
                point();
                let old = self.0.fetch_or(value, SeqCst);
                wrote();
                old
            }

            pub(crate) fn fetch_and(&self, value: $int, _: Ordering) -> $int {
                point();
                let old = self.0.fetch_and(value, SeqCst);
                wrote();
                old
            }
        }
    };
}

model_atomic!(AtomicU32, StdU32, u32);

model_atomic!(AtomicU64, StdU64, u64);

/// A scheduling choice of one run.
#[derive(Clone, Copy, Debug)]
struct Choice {
    options: usize,
    chosen: usize,
}

struct Sched {
    done: Vec<bool>,
    current: usize,
    prefix: Vec<usize>,
    trace: Vec<Choice>,
    preemptions: usize,
    bound: usize,
    /// Threads that wait for another thread to write.
    blocked: Vec<bool>,
    failed: Option<String>,
}

impl Sched {
    /// Runnable threads in the order tried: `from` first, then the others after it.
    fn options(&self, from: usize) -> Vec<usize> {
        let n = self.done.len();
        let mut options: Vec<usize> = (1..n)
            .map(|i| (from + i) % n)
            .filter(|&t| !self.done[t] && !self.blocked[t])
            .collect();
        if self.done[from] || self.blocked[from] {
            return options;
        }
        if self.preemptions >= self.bound {
            return vec![from];
        }
        options.insert(0, from);
        options
    }

    /// Fails the run if threads are left and all of them wait.
    fn stuck(&mut self) -> bool {
        let waiting: Vec<usize> = (0..self.done.len()).filter(|&t| !self.done[t]).collect();
        if waiting.is_empty() || waiting.iter().any(|&t| !self.blocked[t]) {
            return false;
        }
        self.failed
            .get_or_insert(format!("threads {waiting:?} wait forever"));
        true
    }

    fn choose(&mut self, options: &[usize]) -> usize {
        if options.len() == 1 {
            return options[0];
        }
        let at = self.trace.len();
        let chosen = self.prefix.get(at).copied().unwrap_or(0);
        assert!(chosen < options.len(), "a run did not repeat its prefix");
        self.trace.push(Choice {
            options: options.len(),
            chosen,
        });
        options[chosen]
    }
}

struct Run {
    sched: Mutex<Sched>,
    wake: Condvar,
}

impl Run {
    fn step(&self, tid: usize, spinning: bool) {
        let mut sched = self.sched.lock().unwrap();
        if sched.failed.is_some() {
            drop(sched);
            panic::panic_any(Aborted);
        }
        sched.blocked[tid] = spinning;
        if sched.stuck() {
            self.wake.notify_all();
            drop(sched);
            panic::panic_any(Aborted);
        }
        let options = sched.options(tid);
        let next = sched.choose(&options);
        if next != tid && !spinning {
            sched.preemptions += 1;
        }
        sched.current = next;
        self.wake.notify_all();
        self.wait(sched, tid);
    }

    fn wait(&self, mut sched: std::sync::MutexGuard<'_, Sched>, tid: usize) {
        while sched.current != tid && sched.failed.is_none() {
            sched = self.wake.wait(sched).unwrap();
        }
        if sched.failed.is_some() {
            drop(sched);
            panic::panic_any(Aborted);
        }
    }

    fn finish(&self, tid: usize, failure: Option<String>) {
        let mut sched = self.sched.lock().unwrap();
        sched.done[tid] = true;
        if let Some(failure) = failure {
            sched.failed.get_or_insert(failure);
        }
        let options = sched.options(tid);
        if !options.is_empty() {
            sched.current = sched.choose(&options);
        } else {
            sched.stuck();
        }
        self.wake.notify_all();
    }

    /// A thread wrote: the waiting threads may go on.
    fn wrote(&self) {
        let mut sched = self.sched.lock().unwrap();
        sched.blocked.iter_mut().for_each(|b| *b = false);
    }
}

/// Unwinds a thread whose run was aborted by another thread's failure.
struct Aborted;

fn with_current(f: impl FnOnce(&Run, usize)) {
    let current = CURRENT.with(|c| c.borrow().clone());
    if let Some((run, tid)) = current {
        f(&run, tid);
    }
}

/// A point where the scheduler may switch threads.
pub(crate) fn point() {
    with_current(|run, tid| run.step(tid, false));
}

/// A model atomic was written.
fn wrote() {
    with_current(|run, _| run.wrote());
}

/// Waiting for another thread: switch to one.
pub(crate) fn spin() {
    let mut modelled = false;
    with_current(|run, tid| {
        modelled = true;
        run.step(tid, true);
    });
    if !modelled {
        std::hint::spin_loop();
    }
}

/// Runs `bodies` as threads over a fresh `setup()` in every schedule with at most `bound`
/// preemptions and calls `check` after each run; returns the number of runs.
pub(crate) fn explore<S: Send + Sync + 'static>(
    bound: usize,
    setup: impl Fn() -> S,
    bodies: Vec<Body<S>>,
    check: impl Fn(&S),
) -> usize {
    let bodies: Arc<Vec<Body<S>>> = Arc::new(bodies);
    let mut prefix = Vec::new();
    let mut runs = 0;
    loop {
        runs += 1;
        assert!(runs <= RUN_LIMIT, "too many schedules");
        let state = Arc::new(setup());
        let run = Arc::new(Run {
            sched: Mutex::new(Sched {
                done: vec![false; bodies.len()],
                current: usize::MAX,
                prefix: prefix.clone(),
                trace: Vec::new(),
                preemptions: 0,
                bound,
                blocked: vec![false; bodies.len()],
                failed: None,
            }),
            wake: Condvar::new(),
        });
        let threads: Vec<_> = (0..bodies.len())
            .map(|tid| {
                let (run, state, bodies) = (run.clone(), state.clone(), bodies.clone());
                thread::spawn(move || {
                    CURRENT.with(|c| *c.borrow_mut() = Some((run.clone(), tid)));
                    let result = panic::catch_unwind(AssertUnwindSafe(|| {
                        run.wait(run.sched.lock().unwrap(), tid);
                        bodies[tid](&state);
                    }));
                    let failure = match result {
                        Ok(()) => None,
                        Err(err) if err.is::<Aborted>() => None,
                        Err(err) => Some(message(&err)),
                    };
                    CURRENT.with(|c| *c.borrow_mut() = None);
                    run.finish(tid, failure);
                })
            })
            .collect();
        {
            let mut sched = run.sched.lock().unwrap();
            let all: Vec<usize> = (0..bodies.len()).collect();
            sched.current = sched.choose(&all);
            run.wake.notify_all();
        }
        for thread in threads {
            thread.join().unwrap();
        }
        let sched = run.sched.lock().unwrap();
        let chosen: Vec<usize> = sched.trace.iter().map(|c| c.chosen).collect();
        if let Some(failure) = &sched.failed {
            panic!("run {runs} failed with choices {chosen:?}: {failure}");
        }
        let result = panic::catch_unwind(AssertUnwindSafe(|| check(&state)));
        if let Err(err) = result {
            panic!(
                "run {runs} with choices {chosen:?}: check: {}",
                message(&err)
            );
        }
        // Depth first: the last choice that has an option left.
        let mut trace = sched.trace.clone();
        drop(sched);
        loop {
            let Some(last) = trace.pop() else {
                return runs;
            };
            if last.chosen + 1 < last.options {
                prefix = trace.iter().map(|c| c.chosen).collect();
                prefix.push(last.chosen + 1);
                break;
            }
        }
    }
}

fn message(err: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = err.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = err.downcast_ref::<&str>() {
        (*s).to_string()
    } else {
        "panic".to_string()
    }
}

// SPDX-License-Identifier: GPL-2.0

//! debugfs and hrtimer sample on the `lunar` crate.
//!
//! At load time the module creates `/sys/kernel/debug/lunar_dbg/` with two files:
//!
//! - `counter`, read-write, starts at 42: `cat` prints the value, `echo 7 >` stores 7;
//! - `sink`, write-only: a write stores the number and prints `sink <- N`.
//!
//! Then it starts a periodic [`HrTimer`] (10 ms) that prints `hrtimer fired N` and stops itself
//! after the fifth expiry, waits for that, and prints `hrtimer count: 5`; then a one-shot timer
//! through each of the other pointer types (`Pin<&T>`, `Pin<&mut T>`, `Pin<KBox<T>>`) fires once.
//! The timer callbacks and the debugfs callbacks are called by C through function pointers, so
//! this is the kCFI check.
//!
//! While a file is open the module cannot be removed: the debugfs fops carry this module as
//! their owner, so `rmmod` fails (EAGAIN: the module is in use) until the file is closed.

use core::fmt;
use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};
use kernel::c_str;
use kernel::sync::{
    Arc,
    ArcBorrow, //
};
use kernel::uaccess::UserSliceReader;
use lunar::debugfs::{
    Dir,
    File,
    Reader, //
};
use lunar::prelude::*;
use lunar::sync::Completion;
use lunar::time::delay::fsleep;
use lunar::time::hrtimer::{
    ArcHrTimerHandle,
    HrTimer,
    HrTimerCallback,
    HrTimerCallbackContext,
    HrTimerPointer,
    HrTimerRestart,
    RelativeMode,
    ScopedHrTimerPointer, //
};
use lunar::time::{
    Delta,
    Monotonic, //
};

lunar::module! {
    type: LunarDbg,
    name: "lunar_dbg",
    authors: ["LunarKernel Developers"],
    description: "debugfs and hrtimer sample on the lunar crate",
    license: "GPL",
}

const PERIOD: Delta = Delta::from_millis(10);
const FIRES: u32 = 5;

/// A number shown and set through debugfs.
///
/// Not a bare `AtomicU32`: 6.12 and 6.18 disagree on the error type a plain value initializes
/// with, and `try_pin_init!` gives the same one on both.
#[pin_data]
struct Value {
    name: &'static str,
    v: AtomicU32,
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.v.load(Ordering::Relaxed))
    }
}

impl Reader for Value {
    fn read_from_slice(&self, reader: &mut UserSliceReader) -> Result {
        self.v.read_from_slice(reader)?;
        pr_info!("{} <- {}\n", self.name, self.v.load(Ordering::Relaxed));
        Ok(())
    }
}

/// The periodic timer and what it counts.
#[pin_data]
struct Ticker {
    #[pin]
    timer: HrTimer<Self>,
    count: AtomicU32,
    #[pin]
    done: Completion,
}

lunar::impl_has_hr_timer! {
    impl HasHrTimer<Self> for Ticker {
        mode: RelativeMode<Monotonic>,
        field: self.timer
    }
}

impl HrTimerCallback for Ticker {
    type Pointer<'a> = Arc<Self>;

    fn run(this: ArcBorrow<'_, Self>, mut ctx: HrTimerCallbackContext<'_, Self>) -> HrTimerRestart {
        let n = this.count.fetch_add(1, Ordering::Relaxed) + 1;
        pr_info!("hrtimer fired {}\n", n);
        if n < FIRES {
            ctx.forward_now(PERIOD);
            HrTimerRestart::Restart
        } else {
            this.done.complete_all();
            HrTimerRestart::NoRestart
        }
    }
}

/// One-shot timers, one per remaining pointer type of `lunar::time::hrtimer` (`Pin<&T>`,
/// `Pin<&mut T>`, `Pin<KBox<T>>`; `Ticker` covers `Arc<T>`), so that each `run` that C calls
/// through `hrtimer.function` fires once.
static PIN_RUNS: AtomicU32 = AtomicU32::new(0);
static PIN_MUT_RUNS: AtomicU32 = AtomicU32::new(0);
static BOX_RUNS: AtomicU32 = AtomicU32::new(0);

const SHOT: Delta = Delta::from_millis(1);
const SHOT_WAIT: Delta = Delta::from_millis(20);

#[pin_data]
struct PinShot {
    #[pin]
    timer: HrTimer<Self>,
}

lunar::impl_has_hr_timer! {
    impl HasHrTimer<Self> for PinShot {
        mode: RelativeMode<Monotonic>,
        field: self.timer
    }
}

impl HrTimerCallback for PinShot {
    type Pointer<'a> = Pin<&'a PinShot>;

    fn run(_this: Pin<&PinShot>, _ctx: HrTimerCallbackContext<'_, Self>) -> HrTimerRestart {
        pr_info!("hrtimer Pin<&T> fired\n");
        PIN_RUNS.fetch_add(1, Ordering::Relaxed);
        HrTimerRestart::NoRestart
    }
}

#[pin_data]
struct PinMutShot {
    #[pin]
    timer: HrTimer<Self>,
}

lunar::impl_has_hr_timer! {
    impl HasHrTimer<Self> for PinMutShot {
        mode: RelativeMode<Monotonic>,
        field: self.timer
    }
}

impl HrTimerCallback for PinMutShot {
    type Pointer<'a> = Pin<&'a mut PinMutShot>;

    fn run(_this: Pin<&mut PinMutShot>, _ctx: HrTimerCallbackContext<'_, Self>) -> HrTimerRestart {
        pr_info!("hrtimer Pin<&mut T> fired\n");
        PIN_MUT_RUNS.fetch_add(1, Ordering::Relaxed);
        HrTimerRestart::NoRestart
    }
}

#[pin_data]
struct BoxShot {
    #[pin]
    timer: HrTimer<Self>,
}

lunar::impl_has_hr_timer! {
    impl HasHrTimer<Self> for BoxShot {
        mode: RelativeMode<Monotonic>,
        field: self.timer
    }
}

impl HrTimerCallback for BoxShot {
    type Pointer<'a> = Pin<KBox<BoxShot>>;

    fn run(_this: Pin<&mut BoxShot>, _ctx: HrTimerCallbackContext<'_, Self>) -> HrTimerRestart {
        pr_info!("hrtimer Pin<KBox<T>> fired\n");
        BOX_RUNS.fetch_add(1, Ordering::Relaxed);
        HrTimerRestart::NoRestart
    }
}

/// Fires each one-shot timer once and prints the counts.
fn one_shots() -> Result {
    let pin = KBox::pin_init(
        try_pin_init!(PinShot { timer <- HrTimer::new() }),
        GFP_KERNEL,
    )?;
    pin.as_ref().start_scoped(SHOT, || fsleep(SHOT_WAIT));

    let mut pin_mut = KBox::pin_init(
        try_pin_init!(PinMutShot { timer <- HrTimer::new() }),
        GFP_KERNEL,
    )?;
    pin_mut.as_mut().start_scoped(SHOT, || fsleep(SHOT_WAIT));

    let boxed = KBox::pin_init(
        try_pin_init!(BoxShot { timer <- HrTimer::new() }),
        GFP_KERNEL,
    )?;
    let handle = boxed.start(SHOT);
    fsleep(SHOT_WAIT);
    drop(handle);

    pr_info!(
        "hrtimer one-shots: Pin<&T> {} Pin<&mut T> {} Pin<KBox<T>> {}\n",
        PIN_RUNS.load(Ordering::Relaxed),
        PIN_MUT_RUNS.load(Ordering::Relaxed),
        BOX_RUNS.load(Ordering::Relaxed)
    );
    Ok(())
}

struct LunarDbg {
    // Fields drop in order: the timer handle cancels the timer, the files go before the directory.
    _timer: ArcHrTimerHandle<Ticker>,
    _counter: Pin<KBox<File<Value>>>,
    _sink: Pin<KBox<File<Value>>>,
    _dir: Dir,
}

impl kernel::Module for LunarDbg {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let dir = Dir::new(c_str!("lunar_dbg"));
        let counter = KBox::pin_init(
            dir.read_write_file(
                c_str!("counter"),
                try_pin_init!(Value {
                    name: "counter",
                    v: AtomicU32::new(42),
                }),
            ),
            GFP_KERNEL,
        )?;
        let sink = KBox::pin_init(
            dir.write_only_file(
                c_str!("sink"),
                try_pin_init!(Value {
                    name: "sink",
                    v: AtomicU32::new(0),
                }),
            ),
            GFP_KERNEL,
        )?;
        pr_info!("debugfs files created\n");

        let ticker = Arc::pin_init(
            try_pin_init!(Ticker {
                timer <- HrTimer::new(),
                count: AtomicU32::new(0),
                done <- Completion::new(),
            }),
            GFP_KERNEL,
        )?;
        let timer = ticker.clone().start(PERIOD);
        ticker.done.wait_for_completion();
        pr_info!("hrtimer count: {}\n", ticker.count.load(Ordering::Relaxed));
        one_shots()?;

        Ok(LunarDbg {
            _timer: timer,
            _counter: counter,
            _sink: sink,
            _dir: dir,
        })
    }
}

impl Drop for LunarDbg {
    fn drop(&mut self) {
        pr_info!("unloaded\n");
    }
}

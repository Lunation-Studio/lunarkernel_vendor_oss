// SPDX-License-Identifier: GPL-2.0-only
//! Pinned elevator state and callback ownership boundary.

#![allow(unsafe_code)]

mod attrs;
mod queue;
mod request;

use crate::policy::{
    Batch,
    Service,
    Timer, //
};
use attrs::*;
use core::cell::{
    Cell,
    UnsafeCell, //
};
use core::mem::{
    offset_of,
    MaybeUninit, //
};
use core::ptr;
use lunar::bindings;
use lunar::block::{
    AllocData,
    Bio,
    Context,
    ElevatorOps,
    HardwareContext,
    Incoming,
    Queue,
    Registration,
    Request,
    Table, //
};
use lunar::ffi::c_int;
use lunar::prelude::*;
use queue::Bucket;
use request::*;

#[expect(
    improper_ctypes,
    reason = "only pointers cross the ABI, including to kernel structs with an empty lock_class_key"
)]
extern "C" {
    fn lunar_cpq_task_css(
        task: *mut bindings::task_struct,
        subsys_id: c_int,
    ) -> *mut bindings::cgroup_subsys_state;
    fn lunar_cpq_mergeable(rq: *mut bindings::request) -> bool;
    fn lunar_cpq_sync_read(opf: u32) -> bool;
    fn lunar_cpq_depth(queue: *mut bindings::request_queue, depth: u32);
    fn lunar_cpq_timer_fn(timer: *mut bindings::hrtimer) -> bindings::hrtimer_restart;
}

/// Whether the current task's cpuset is named exactly `background`.
///
/// Only the last name of the cpuset is compared, under one RCU read section, as in the stock
/// module, without the path walk and rename lock of a full cgroup path comparison.
fn stock_background() -> bool {
    const NAME: &[u8] = b"background\0";
    let _rcu = lunar::sync::rcu::read_lock();
    // SAFETY: current is live. The RCU read section keeps its css set, the cpuset css, its
    // cgroup, kernfs node and the node's RCU-managed name alive until the guard drops. The name
    // pointer is loaded once like rcu_dereference and compared up to the first difference or
    // its terminator, like strcmp.
    unsafe {
        let css = lunar_cpq_task_css(
            lunar::task::current().as_ptr(),
            bindings::cgroup_subsys_id_cpuset_cgrp_id as c_int,
        );
        if css.is_null() || (*css).cgroup.is_null() || (*(*css).cgroup).kn.is_null() {
            return false;
        }
        let name = ptr::read_volatile(ptr::addr_of!((*(*(*css).cgroup).kn).name)).cast::<u8>();
        if name.is_null() {
            return false;
        }
        for (index, &byte) in NAME.iter().enumerate() {
            if *name.add(index) != byte {
                return false;
            }
        }
        true
    }
}

/// Whether the current task counts as background: the stock check, or what `bg_source` selects.
fn background() -> bool {
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    {
        crate::bg::background(stock_background)
    }
    #[cfg(not(CONFIG_LUNAR_CORE_CTX))]
    {
        stock_background()
    }
}

pub(crate) struct State {
    lock: UnsafeCell<MaybeUninit<bindings::spinlock_t>>,
    timer: UnsafeCell<MaybeUninit<bindings::hrtimer>>,
    groups: [[Bucket; 3]; 2],
    outstanding: Cell<i32>,
    service: Service,
    batch: Batch,
    settings: Settings,
}

// SAFETY: Core pins State. All Cells, cursors and intrusive links use the IRQ-safe lock.
// Lockless has_work only samples pinned heads through list_empty_careful. Settings are atomic.
unsafe impl Sync for State {}

type Ctx = Context<State>;

impl State {
    fn locked<T>(&self, callback: impl FnOnce() -> T) -> T {
        let lock = self.lock.get().cast();
        // SAFETY: Start initializes the pinned lock before publishing any callback.
        let flags = unsafe { bindings::_raw_spin_lock_irqsave(lock) };
        let result = callback();
        // SAFETY: This non-sleeping closure returns on the acquiring CPU with flags intact.
        unsafe { bindings::_raw_spin_unlock_irqrestore(lock, flags) };
        result
    }

    fn timer(&self) -> *mut bindings::hrtimer {
        self.timer.get().cast()
    }

    fn group_work(&self, group: usize) -> bool {
        self.groups[group].iter().any(Bucket::work)
    }

    fn select_group(&self) -> usize {
        let timeouts = [
            self.settings.get(FORE) as u64,
            self.settings.get(BACK) as u64,
        ];
        let pressure = self.outstanding.get() >= self.settings.get(THRESHOLD);
        let (group, timer) =
            self.service
                .select(|group| self.group_work(group), timeouts, pressure);
        match timer {
            Timer::Arm => {
                let ns = i64::from(self.settings.get(SLICE)) * 1_000_000;
                if self.settings.get(LOG) != 0 {
                    lunar::pr_raw!(
                        err,
                        "cpq:cpq_arm_slice_timer 680 hrtimer_start  pid: {} sl : {}\n",
                        lunar::task::current().pid(),
                        ns
                    );
                }
                // SAFETY: Start initialized this pinned timer. The queue lock serializes arming.
                unsafe {
                    bindings::hrtimer_start_range_ns(
                        self.timer(),
                        ns,
                        0,
                        bindings::hrtimer_mode_HRTIMER_MODE_REL,
                    )
                };
            }
            Timer::Cancel => {
                // SAFETY: Try-cancel cannot wait for the callback holding or waiting for this lock.
                unsafe { bindings::hrtimer_try_to_cancel(self.timer()) };
            }
            Timer::Keep => {}
        }
        group
    }
}

#[no_mangle]
extern "C" fn lunar_cpq_elapsed(timer: *mut bindings::hrtimer) -> u32 {
    // SAFETY: This trampoline only serves State.timer. Exit cancels synchronously before free.
    let state = unsafe { &*timer.byte_sub(offset_of!(State, timer)).cast::<State>() };
    state.locked(|| {
        state.service.elapsed();
        if state.settings.get(LOG) != 0 {
            lunar::pr_raw!(
                err,
                "cpq:cpq_idle_slice_timer 664  pid: {}\n",
                lunar::task::current().pid()
            );
        }
    });
    bindings::hrtimer_restart_HRTIMER_NORESTART
}

fn update_depth(ctx: &Ctx) {
    let depth = ((u64::from(ctx.queue().depth()) * 3 / 4) as u32).max(1);
    ctx.data().settings.update_depth(depth);
}

pub(crate) struct Ops;

// SAFETY: Core owns request storage until finish. Queue entries and cursors borrow only
// linked requests. Removal and synchronous merge reentry use the same queue lock.
unsafe impl ElevatorOps for Ops {
    type Data = State;

    const RB_NEIGHBORS: bool = true;
    const SINGLE_QUEUE: bool = true;

    fn init(_queue: Queue<'_>) -> Result<State> {
        Ok(State {
            lock: UnsafeCell::new(MaybeUninit::uninit()),
            timer: UnsafeCell::new(MaybeUninit::uninit()),
            groups: core::array::from_fn(|_| core::array::from_fn(|_| Bucket::new())),
            outstanding: Cell::new(0),
            service: Service::default(),
            batch: Batch::new(),
            settings: Settings::new(),
        })
    }

    fn start(ctx: &Ctx) -> Result {
        let state = ctx.data();
        // SAFETY: Core has pinned the context at its final address and has yet to publish it.
        unsafe {
            bindings::block_spin_init(state.lock.get().cast());
            bindings::hrtimer_setup(
                state.timer(),
                Some(lunar_cpq_timer_fn),
                bindings::CLOCK_MONOTONIC as bindings::clockid_t,
                bindings::hrtimer_mode_HRTIMER_MODE_REL,
            );
            for bucket in state.groups.iter().flatten() {
                bucket.init_lists();
            }
        }
        Ok(())
    }

    fn exit(ctx: &Ctx) {
        // SAFETY: Core has drained I/O. Cancel outside the lock and join every timer callback.
        unsafe { bindings::hrtimer_cancel(ctx.data().timer()) };
        queue::exit_stats(ctx.data());
    }

    fn init_hctx(ctx: &Ctx, hctx: HardwareContext<'_>, _index: u32) -> Result {
        update_depth(ctx);
        // SAFETY: Scheduler tag installation is complete and core excludes I/O at init.
        unsafe { hctx.set_min_shallow_depth(1) };
        Ok(())
    }

    fn depth_updated(ctx: &Ctx, _hctx: Option<HardwareContext<'_>>) {
        update_depth(ctx);
        // SAFETY: r66 quiesces the queue and installs all tag sets before the queue-wide update.
        unsafe { lunar_cpq_depth(ctx.queue().as_ptr(), 1) };
    }

    fn limit_depth(ctx: &Ctx, opf: u32, data: AllocData<'_>) {
        // SAFETY: The helper only tests the passed operation bits.
        if !unsafe { lunar_cpq_sync_read(opf) } {
            data.set_shallow_depth(ctx.data().settings.get(DEPTH) as u32);
        }
    }

    extern "C" fn prepare_request(rq: Request<'_>) {
        // SAFETY: Core transfers exclusive ownership of both private slots during prepare.
        unsafe {
            set_private::<0>(rq.as_ptr(), ptr::null_mut());
            set_private::<1>(rq.as_ptr(), ptr::null_mut());
        }
    }

    extern "C" fn finish_request(rq: Request<'_>) {
        // SAFETY: Slot zero is null on bypass and otherwise holds this request's pinned State.
        if let Some(state) = unsafe { private::<0>(rq.as_ptr()).cast::<State>().as_ref() } {
            state.locked(|| {
                // SAFETY: The last insertion saved the group and class before handing off the request.
                let bucket = unsafe { queue::owner(state, rq.as_ptr()) };
                bucket.complete();
                state
                    .outstanding
                    .set(state.outstanding.get().wrapping_sub(1));
            });
        }
    }

    fn bio_merge(ctx: &Ctx, bio: Bio<'_>, segments: u32) -> bool {
        let mut free = ptr::null_mut();
        // SAFETY: The queue lock protects the hash and synchronous merge callbacks.
        let merged = ctx.data().locked(|| unsafe {
            blk_mq_sched_try_merge(ctx.queue().as_ptr(), bio.as_ptr(), segments, &mut free)
        });
        if !free.is_null() {
            // SAFETY: The merger transferred exclusive ownership. Finish may acquire the queue lock.
            unsafe { bindings::blk_mq_free_request(free) };
        }
        merged
    }

    fn request_merge<'a>(ctx: &'a Ctx, bio: Bio<'_>) -> Option<(Request<'a>, u32)> {
        // SAFETY: This callback runs synchronously inside the locked bio merge.
        unsafe { queue::find_merge(ctx.data(), bio) }
    }

    fn request_merged(ctx: &Ctx, rq: Request<'_>, kind: u32) {
        // SAFETY: The core retains the survivor under our merge lock and has updated its sector.
        unsafe { queue::reposition(ctx.data(), rq.as_ptr(), kind) };
    }

    fn requests_merged(ctx: &Ctx, rq: Request<'_>, next: Request<'_>) {
        // SAFETY: Both requests are retained through synchronous reentry under our queue lock.
        unsafe { queue::merged(ctx.data(), rq.as_ptr(), next.as_ptr()) };
    }

    fn insert_requests(ctx: &Ctx, list: &mut Incoming<'_>, flags: u32) {
        // SAFETY: The block core transfers the exclusive incoming list to this scheduler.
        unsafe { queue::insert(ctx, list.as_ptr(), flags) };
    }

    fn dispatch(ctx: &Ctx) -> Option<Request<'_>> {
        // SAFETY: The lock retains all candidates until exactly one is detached for the core.
        ctx.data().locked(|| unsafe { queue::dispatch(ctx.data()) })
    }

    fn has_work(ctx: &Ctx) -> bool {
        ctx.data().group_work(0) || ctx.data().group_work(1)
    }
}

static ELEVATOR: Table<Ops> = Table::new();

pub(crate) fn register(module: &'static ThisModule) -> Result<Registration<Ops>> {
    // SAFETY: The module owns registration and all attribute entries have static lifetime.
    unsafe { ELEVATOR.register(module, c_str!("cpq"), c_str!("cpq"), attrs::table()) }
}

// SPDX-License-Identifier: GPL-2.0-only
//! Pinned elevator state, callback ownership boundary and intrusive request operations,
//! serialized by the scheduler's existing lock.

#![allow(unsafe_code)]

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

use lunar::ffi::c_void;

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

use lunar::cgroup::SubsysId;

use lunar::prelude::*;

use crate::queue::{
    Batch,
    Service,
    Timer, //
};

use crate::settings::{
    Settings,
    BACK,
    DEPTH,
    FORE,
    LOG,
    SLICE,
    THRESHOLD, //
};

use queue::Bucket;

use generated::{
    blk_mq_sched_try_merge,
    lunar_cpq_timer_fn, //
};

pub(crate) use settings::{
    msecs,
    ticks, //
};

mod queue;
mod settings;

mod generated {
    #![allow(
        dead_code,
        improper_ctypes,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        unused_imports,
        reason = "the bindings mirror the C declarations and vary with the kernel configuration"
    )]

    use lunar::bindings::*;

    include!("ffi_bindings.rs");
}

const EMPTY_LIST: UnsafeCell<bindings::list_head> = UnsafeCell::new(bindings::list_head {
    next: ptr::null_mut(),
    prev: ptr::null_mut(),
});

const EMPTY_TREE: UnsafeCell<bindings::rb_root> = UnsafeCell::new(bindings::rb_root {
    rb_node: ptr::null_mut(),
});

type Ctx = Context<State>;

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
                    lunar::pr_err!(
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
        unsafe { ctx.queue().set_min_shallow_depth(1) };
    }

    fn limit_depth(ctx: &Ctx, opf: u32, data: AllocData<'_>) {
        if !lunar::block::is_sync_read(opf) {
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

/// Initialize a list only after its storage is pinned and before exposing it to other CPUs.
#[inline(always)]
unsafe fn list_init(list: *mut bindings::list_head) {
    // SAFETY: unpublished, exclusive storage; writes are at the list's final address.
    unsafe {
        list.write(bindings::list_head {
            next: list,
            prev: list,
        })
    };
}

/// The caller owns the initialized list or holds the scheduler lock.
#[inline(always)]
unsafe fn list_first(list: *mut bindings::list_head) -> *mut bindings::request {
    // SAFETY: the list is initialized and not mutated during the read; non-head links are requests.
    unsafe {
        let first = ptr::addr_of!((*list).next).read_volatile();
        if first == list {
            ptr::null_mut()
        } else {
            first
                .byte_sub(offset_of!(bindings::request, __bindgen_anon_1))
                .cast()
        }
    }
}

/// The live request must be in the list-link phase of its queuelist/rq_next union.
#[inline(always)]
unsafe fn link(rq: *mut bindings::request) -> *mut bindings::list_head {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { ptr::addr_of_mut!((*rq).__bindgen_anon_1.queuelist) }
}

/// The caller holds exclusive mutation rights to the request's list links.
#[inline(always)]
unsafe fn linked(rq: *mut bindings::request) -> bool {
    // SAFETY: request-owned queuelist is initialized and its next pointer is stable.
    unsafe {
        let node = link(rq);
        ptr::addr_of!((*node).next).read_volatile() != node
    }
}

/// This request is in the scheduler RB phase, with a valid or cleared node.
#[inline(always)]
unsafe fn rb_link(rq: *mut bindings::request) -> *mut bindings::rb_node {
    // SAFETY: deriving the address neither reads nor borrows the union.
    unsafe { ptr::addr_of_mut!((*rq).__bindgen_anon_3.rb_node) }
}

/// The node is embedded in a live request retained by the locked tree.
#[inline(always)]
unsafe fn node_request(node: *mut bindings::rb_node) -> *mut bindings::request {
    // SAFETY: the offset is from the target binding for the rb_node union.
    unsafe {
        node.byte_sub(offset_of!(bindings::request, __bindgen_anon_3))
            .cast()
    }
}

/// The scheduler lock protects the initialized or cleared RB node.
#[inline(always)]
unsafe fn in_tree(rq: *mut bindings::request) -> bool {
    // SAFETY: RB_EMPTY_NODE compares the parent/color word to the node address.
    unsafe {
        let node = rb_link(rq);
        (*node).__rb_parent_color != node as _
    }
}

/// Borrows a request in the locked, live scheduler phase.
#[inline(always)]
unsafe fn view<'a>(rq: *mut bindings::request) -> Request<'a> {
    // SAFETY: caller retains the non-null request and serializes mutations to its block fields.
    unsafe { Request::from_raw(rq) }
}

/// The caller retains this prepared request and its phase's private slot access.
#[inline(always)]
unsafe fn private<const SLOT: usize>(rq: *mut bindings::request) -> *mut c_void {
    // SAFETY: compile-time slot, initialized by prepare and retained to finish.
    unsafe { (*rq).elv.priv_[SLOT] }
}

/// The caller owns these slots or holds the scheduler lock before request dispatch.
#[inline(always)]
unsafe fn set_private<const SLOT: usize>(rq: *mut bindings::request, value: *mut c_void) {
    // SAFETY: this compile-time slot is writable in the caller's request phase.
    unsafe { (*rq).elv.priv_[SLOT] = value };
}

/// Whether the current task's cpuset is named exactly `background`.
///
/// Only the last name of the cpuset is compared, under one RCU read section, as in the stock
/// module, without the path walk and rename lock of a full cgroup path comparison.
fn stock_background() -> bool {
    const NAME: &[u8] = b"background\0";
    let rcu = lunar::sync::rcu::read_lock();
    let current = lunar::task::current();
    let Some(css) = lunar::cgroup::task_css(&current, SubsysId::Cpuset, &rcu) else {
        return false;
    };
    let css = css.as_ptr();
    // SAFETY: The RCU read section keeps the cpuset css, its cgroup, kernfs node and the node's
    // RCU-managed name alive until the guard drops. The name pointer is loaded once like
    // rcu_dereference and compared up to the first difference or its terminator, like strcmp.
    unsafe {
        if (*css).cgroup.is_null() || (*(*css).cgroup).kn.is_null() {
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

#[lunar::c_fn(lunar_cpq_timer_fn)]
fn lunar_cpq_timer_fn_rust(timer: *mut bindings::hrtimer) -> u32 {
    // SAFETY: This trampoline only serves State.timer. Exit cancels synchronously before free.
    let state = unsafe { &*timer.byte_sub(offset_of!(State, timer)).cast::<State>() };
    state.locked(|| {
        state.service.elapsed();
        if state.settings.get(LOG) != 0 {
            lunar::pr_err!(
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

pub(crate) fn register(module: &'static ThisModule) -> Result<Registration<Ops>> {
    // SAFETY: The module owns registration and all attribute entries have static lifetime.
    unsafe { ELEVATOR.register(module, c"cpq", c"cpq", settings::table()) }
}

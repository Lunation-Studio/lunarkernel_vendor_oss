// SPDX-License-Identifier: GPL-2.0
//! CPQ queue state, request ownership, and scheduler callbacks.

use super::{
    allocate,
    cgroup,
    free,
    ms_to_ticks,
    now,
    oem,
    request::*,
    ticks_to_ms,
    with_lock, //
};
use crate::{
    Handle,
    LEVELS, //
};
use core::{
    cell::{
        Cell,
        UnsafeCell, //
    },
    mem::MaybeUninit,
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicI32,
        AtomicU32,
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use kernel::c_str;
use lunar::ffi::c_void;
use lunar::{
    bindings::{
        self,
        request as RawRequest, //
    },
    block::{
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
    },
    prelude::*, //
};

struct Level {
    // Index 0: priority dispatch; indices 1/2: read/write FIFO.
    lists: [UnsafeCell<bindings::list_head>; 3],
    roots: [UnsafeCell<bindings::rb_root>; 2],
    last_pos: [Cell<u64>; 2],
    inserted: AtomicU32,
    merged: AtomicU32,
    dispatched: AtomicU32,
    completed: AtomicU32,
    budget: AtomicU32,
    used: Cell<u32>,
}

impl Level {
    const fn new(budget: u32) -> Self {
        Self {
            lists: [EMPTY_LIST; 3],
            roots: [EMPTY_TREE; 2],
            last_pos: [const { Cell::new(0) }; 2],
            inserted: AtomicU32::new(0),
            merged: AtomicU32::new(0),
            dispatched: AtomicU32::new(0),
            completed: AtomicU32::new(0),
            budget: AtomicU32::new(budget),
            used: Cell::new(0),
        }
    }

    fn list(&self, index: usize) -> *mut bindings::list_head {
        self.lists[index].get()
    }

    fn root(&self, dir: usize) -> *mut bindings::rb_root {
        self.roots[dir].get()
    }

    fn active(&self) -> bool {
        self.inserted.load(Relaxed) != self.completed.load(Relaxed)
    }

    fn handle(&self) -> Handle {
        (self as *const Self).cast_mut().cast()
    }
}

struct State {
    levels: [Level; LEVELS],
    last_dir: Cell<usize>,
    batching: Cell<u32>,
    starved: Cell<u32>,
    expire: [AtomicI32; 2],
    fifo_batch: AtomicI32,
    writes_starved: AtomicI32,
    front_merges: AtomicI32,
    async_depth: AtomicU32,
    aging: [AtomicU64; LEVELS],
    depth_pct: [AtomicU32; LEVELS],
    log: AtomicI32,
}

impl State {
    const fn new() -> Self {
        Self {
            levels: [
                Level::new(8),
                Level::new(4),
                Level::new(2),
                Level::new(1),
                Level::new(1),
            ],
            last_dir: Cell::new(1),
            batching: Cell::new(0),
            starved: Cell::new(0),
            expire: [AtomicI32::new(1), AtomicI32::new(2)],
            fifo_batch: AtomicI32::new(16),
            writes_starved: AtomicI32::new(2),
            front_merges: AtomicI32::new(1),
            async_depth: AtomicU32::new(0),
            aging: [
                AtomicU64::new(1),
                AtomicU64::new(2),
                AtomicU64::new(4),
                AtomicU64::new(8),
                AtomicU64::new(16),
            ],
            depth_pct: [
                AtomicU32::new(100),
                AtomicU32::new(100),
                AtomicU32::new(100),
                AtomicU32::new(75),
                AtomicU32::new(50),
            ],
            log: AtomicI32::new(0),
        }
    }
}

pub(crate) struct QueueState {
    lock: UnsafeCell<MaybeUninit<bindings::spinlock_t>>,
    state: NonNull<State>,
}

// SAFETY: published state is retained by the core; non-atomic scheduler mutations only
// occur under this queue's existing IRQ-safe lock, including synchronous merge reentry.
unsafe impl Sync for QueueState {}

impl Drop for QueueState {
    fn drop(&mut self) {
        // SAFETY: the context owns the state allocation and core has drained every reader.
        unsafe { free(self.state) };
    }
}

type Ctx = Context<QueueState>;

#[inline(always)]
fn state(ctx: &Ctx) -> &State {
    // SAFETY: this context pins the state; callers serialize non-atomic access with locked.
    unsafe { ctx.data().state.as_ref() }
}

#[inline(always)]
fn locked<T>(ctx: &Ctx, f: impl FnOnce() -> T) -> T {
    // SAFETY: queue start initializes its lock before any callback; callbacks are not recursive
    // lock users (the synchronous merge callbacks use the lock already taken by their caller).
    unsafe { with_lock(ctx.data().lock.get().cast(), f) }
}

fn stock_background() -> bool {
    if let Some(matched) = lunar::cgroup::current_cpuset_name_matches(c_str!("background"), false) {
        return matched;
    }
    let mut name = [0; 11];
    !cgroup::cpuset_name(&mut name) || &name == b"background\0"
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

unsafe fn classify(rq: Option<Request<'_>>) -> usize {
    if let Some(level) = oem::task_level() {
        return level;
    }
    if let Some(rq) = rq {
        let mut bio = rq.bio();
        if let Some(first) = bio {
            match first.ioprio() >> 13 {
                1 => return 0,
                3 => {
                    if background() {
                        return 4;
                    }
                    // The stock code reloads rq->bio after its first RCU section.
                    bio = rq.bio();
                }
                _ => {}
            }
            if let Some(bio) = bio {
                // SAFETY: this bio belongs to a live, queue-entered CPQ request; deactivation waits for drain.
                if let Some(value) = unsafe { cgroup::bio_level(bio) } {
                    if value < LEVELS as u32 {
                        return value as usize;
                    }
                    // Deviation: invalid E, including stock's OOB index 5,
                    // takes the normal no-level fallback instead of a trap.
                }
            }
        }
    }
    if background() {
        3
    } else {
        2
    }
}

unsafe fn direction(rq: *mut RawRequest) -> usize {
    // SAFETY: the caller retains this request and serializes its command fields.
    (unsafe { view(rq).opf() } & 1) as usize
}

unsafe fn cached_level(rq: *mut RawRequest) -> Option<usize> {
    // The stock merge callbacks read the LOW 32 bits, unlike their full-slot
    // equality comparison. Index 5 is a sentinel, never a sixth level.
    // SAFETY: merge paths retain the prepared request and serialize private-slot access.
    let value = unsafe { private::<1>(rq) } as usize as u32;
    if value < LEVELS as u32 {
        Some(value as usize)
    } else {
        None
    }
}

fn hash_eligible(opf: u32, flags: u32) -> bool {
    let op = opf & 0xff;
    op & 0xfe != 0x22 && !matches!(op, 2 | 7 | 9) && opf & 0x64000 == 0 && flags & 0x100b == 0
}

unsafe fn insert(ctx: &Ctx, list: *mut bindings::list_head, flags: u32) {
    let s = state(ctx);
    let q = ctx.queue().as_ptr();
    let free = EMPTY_LIST;
    let free_list = free.get();
    // SAFETY: this stack-local list is initialized at its final address.
    unsafe { list_init(free_list) };
    // SAFETY: the scheduler lock protects links and metadata. The queue-use pin excludes policy deactivation.
    locked(ctx, || unsafe {
        loop {
            let rq = list_first(list);
            if rq.is_null() {
                break;
            }
            bindings::block_list_del_init(link(rq));
            let initial_opf = view(rq).opf();
            let index = classify(Some(view(rq)));
            let level = &s.levels[index];
            set_private::<1>(rq, index as Handle);
            let old = private::<0>(rq).cast::<Level>();
            if old.cast::<c_void>() != level.handle() {
                if let Some(old) = old.as_ref() {
                    old.inserted.fetch_sub(1, Relaxed);
                }
                level.inserted.fetch_add(1, Relaxed);
                set_private::<0>(rq, level.handle());
            }
            // Reentrant merge callbacks only share &State, never &mut State.
            if blk_mq_sched_try_insert_merge(q, rq, free_list) {
                continue;
            }
            bindings::block_trace_insert(rq);
            if flags & 1 != 0 {
                bindings::block_list_add(link(rq), level.list(0), true);
                (*rq).fifo_time = now();
            } else {
                elv_rb_add(level.root(direction(rq)), rq);
                if hash_eligible(view(rq).opf(), view(rq).flags()) {
                    elv_rqhash_add(q, rq);
                    if (*q).last_merge.is_null() {
                        (*q).last_merge = rq;
                    }
                }
                let dir = (initial_opf & 1) as usize;
                (*rq).fifo_time = now().wrapping_add(s.expire[dir].load(Relaxed) as i64 as u64);
                bindings::block_list_add(link(rq), level.list(dir + 1), false);
            }
        }
    });
    loop {
        // SAFETY: only this callback owns the initialized free list after unlocking.
        let rq = unsafe { list_first(free_list) };
        if rq.is_null() {
            break;
        }
        // SAFETY: the merge helper transferred this redundant request to the private free list.
        unsafe {
            bindings::block_list_del_init(link(rq));
            bindings::blk_mq_free_request(rq);
        }
    }
}

fn has_work(ctx: &Ctx) -> bool {
    let s = state(ctx);
    s.levels.iter().any(|level| {
        (0..3).any(|index| {
            // SAFETY: core retains the pinned head. Careful-empty reads links only as a hint.
            !unsafe { bindings::block_list_empty(level.list(index)) }
        })
    })
}

fn bio_merge(ctx: &Ctx, bio: Bio<'_>, segs: u32) -> bool {
    let mut free = ptr::null_mut();
    // SAFETY: the queue and submission bio remain live; the lock serializes reentrant merge callbacks.
    let result = locked(ctx, || unsafe {
        blk_mq_sched_try_merge(ctx.queue().as_ptr(), bio.as_ptr(), segs, &mut free)
    });
    if !free.is_null() {
        // SAFETY: the helper hands ownership of a merged-away request back for freeing outside the lock.
        unsafe { bindings::blk_mq_free_request(free) };
    }
    result
}

unsafe fn request_merge<'a>(ctx: &'a Ctx, bio: Bio<'_>) -> Option<(Request<'a>, u32)> {
    let state = state(ctx);
    if state.front_merges.load(Relaxed) == 0 {
        return None;
    }
    let sector = bio.end_sector();
    // SAFETY: elv_merge reenters synchronously from our locked try_bio_merge.
    unsafe {
        for level in &state.levels {
            let dir = (bio.opf() & 1) as usize;
            let rq = elv_rb_find(level.root(dir), sector);
            if rq.is_null() || view(rq).sector() != sector {
                continue;
            }
            if elv_bio_merge_ok(rq, bio.as_ptr()) {
                let request = view(rq);
                let kind = if request.opf() & 0xff == 3
                    && (*request.queue().as_ptr()).limits.max_discard_segments > 1
                {
                    3
                } else {
                    1
                };
                return Some((request, kind));
            }
        }
        None
    }
}

unsafe fn request_merged(ctx: &Ctx, rq: *mut RawRequest, kind: u32) {
    // SAFETY: this merge reentry still holds the scheduler lock and retains the prepared request.
    let Some(index) = (unsafe { cached_level(rq) }) else {
        return;
    };
    if kind != 1 {
        return;
    }
    let level = &state(ctx).levels[index];
    // SAFETY: the scheduler lock protects the node and root; only valid front merges reposition it.
    unsafe {
        if in_tree(rq) && !(*level.root(direction(rq))).rb_node.is_null() {
            elv_rb_del(level.root(direction(rq)), rq);
            elv_rb_add(level.root(direction(rq)), rq);
        }
    }
}

unsafe fn remove_tree_and_hash(level: &Level, rq: *mut RawRequest) {
    // SAFETY: caller holds the scheduler lock for the node, tree, hash and last_merge.
    unsafe {
        if in_tree(rq) {
            let root = level.root(direction(rq));
            if !(*root).rb_node.is_null() {
                elv_rb_del(root, rq);
            } else {
                clear_tree(rq);
            } // Deviation: recover a missing tree, no BUG.
        }
        elv_rqhash_del(view(rq).queue().as_ptr(), rq);
        let q = view(rq).queue().as_ptr();
        if (*q).last_merge == rq {
            (*q).last_merge = ptr::null_mut();
        }
    }
}

unsafe fn requests_merged(ctx: &Ctx, rq: *mut RawRequest, next: *mut RawRequest) {
    // SAFETY: the core retains both prepared requests during synchronous merge reentry under the lock.
    let Some(index) = (unsafe { cached_level(next) }) else {
        return;
    };
    let level = &state(ctx).levels[index];
    level.merged.fetch_add(1, Relaxed);
    // SAFETY: the same lock serializes both FIFO links, private slots, and removal from the tree/hash.
    unsafe {
        if private::<1>(rq) == private::<1>(next)
            && linked(rq)
            && linked(next)
            && ((*next).fifo_time.wrapping_sub((*rq).fifo_time) as i64) < 0
        {
            bindings::block_list_move(link(rq), link(next));
            (*rq).fifo_time = (*next).fifo_time;
        }
        bindings::block_list_del_init(link(next));
        remove_tree_and_hash(level, next);
    }
}

unsafe fn lower_bound(level: &Level, dir: usize) -> *mut RawRequest {
    // SAFETY: the caller holds the scheduler lock and uses a valid root index.
    let mut node = unsafe { (*level.root(dir)).rb_node };
    let mut found = ptr::null_mut();
    while !node.is_null() {
        // SAFETY: the locked tree retains each non-null node in its enclosing live request.
        let rq = unsafe { node_request(node) };
        // SAFETY: the locked tree retains the request and serializes its position.
        let right = unsafe { view(rq).sector() } < level.last_pos[dir].get();
        if !right {
            found = rq;
        }
        // SAFETY: the linked node and both child pointers remain stable under the scheduler lock.
        node = unsafe {
            if right {
                (*node).rb_right
            } else {
                (*node).rb_left
            }
        };
    }
    found
}

unsafe fn eligible(s: &State, rq: *mut RawRequest, cutoff: u64) -> bool {
    // SAFETY: the lock retains and serializes this queued request.
    let dir = unsafe { direction(rq) };
    // SAFETY: the queued request has an initialized FIFO timestamp protected by the lock.
    let expires = unsafe { (*rq).fifo_time };
    (cutoff
        .wrapping_sub(expires)
        .wrapping_add(s.expire[dir].load(Relaxed) as i64 as u64) as i64)
        >= 0
}

unsafe fn expired(rq: *mut RawRequest) -> bool {
    // SAFETY: the caller's scheduler lock retains and serializes a non-null FIFO head.
    !rq.is_null() && (unsafe { now().wrapping_sub((*rq).fifo_time) } as i64) >= 0
}

unsafe fn start(level: &Level, rq: *mut RawRequest, dir: usize) -> *mut RawRequest {
    // SAFETY: the selected request is live and stable under the scheduler lock.
    level.last_pos[dir].set(unsafe { view(rq).sector() });
    level.dispatched.fetch_add(1, Relaxed);
    // SAFETY: the scheduler owns the request, before handing it back to dispatch.
    unsafe { (*rq).rq_flags |= 1 << bindings::__RQF_STARTED };
    rq
}

unsafe fn select(s: &State, level: &Level, cutoff: u64) -> *mut RawRequest {
    // SAFETY: the lock retains and serializes all list/tree entries and scheduler state selected here.
    unsafe {
        let head = list_first(level.list(0));
        if !head.is_null() {
            // A blocked priority head blocks the entire level's ordinary FIFO.
            if !eligible(s, head, cutoff) {
                return ptr::null_mut();
            }
            bindings::block_list_del_init(link(head));
            return start(level, head, direction(head));
        }
        let mut dir = s.last_dir.get();
        if dir > 1 {
            // Deviation: repair invalid last_dir instead of taking a bounds trap.
            dir = 1;
            s.last_dir.set(dir);
            s.batching.set(0);
        }
        let fifo = list_first(level.list(dir + 1));
        let mut rq = if expired(fifo) {
            fifo
        } else {
            lower_bound(level, dir)
        };
        if !rq.is_null() && s.batching.get() < s.fifo_batch.load(Relaxed) as u32 {
            dir = direction(rq);
        } else {
            let read = list_first(level.list(1));
            let write = list_first(level.list(2));
            if !read.is_null() {
                dir = 0;
                if !write.is_null() {
                    let old = s.starved.get();
                    s.starved.set(old.wrapping_add(1));
                    if old >= s.writes_starved.load(Relaxed) as u32 {
                        dir = 1;
                    }
                }
            } else if !write.is_null() {
                dir = 1;
            } else {
                return ptr::null_mut();
            }
            if dir == 1 {
                s.starved.set(0);
            }
            let fifo = if dir == 0 { read } else { write };
            rq = lower_bound(level, dir);
            // Deviation: an inconsistent empty tree falls back to the FIFO
            // head rather than BUG. Normal lower-bound/expiry order is stock.
            if expired(fifo) || rq.is_null() {
                rq = fifo;
            }
            if rq.is_null() {
                return ptr::null_mut();
            }
            s.last_dir.set(dir);
            s.batching.set(0);
        }
        // Failed aging attempts intentionally retain the direction/starvation
        // changes above. FIFO expiry samples jiffies separately from cutoff.
        if !eligible(s, rq, cutoff) {
            return ptr::null_mut();
        }
        s.batching.set(s.batching.get().wrapping_add(1));
        bindings::block_list_del_init(link(rq));
        remove_tree_and_hash(level, rq);
        start(level, rq, dir)
    }
}

fn dispatch(ctx: &Ctx) -> Option<Request<'_>> {
    // Stock samples before acquiring the lock.
    let now = now();
    let s = state(ctx);
    // SAFETY: the lock retains all queued requests and serializes selection, budgets and links.
    locked(ctx, || unsafe {
        let mut rq = ptr::null_mut();
        for (index, level) in s.levels.iter().enumerate() {
            if level.active() {
                rq = select(s, level, now.wrapping_sub(s.aging[index].load(Relaxed)));
                if !rq.is_null() {
                    break;
                }
            }
        }
        let mut retry = None;
        if rq.is_null() {
            for (index, level) in s.levels.iter().enumerate() {
                if !level.active() {
                    continue;
                }
                if index == 0 || level.used.get() < level.budget.load(Relaxed) {
                    rq = select(s, level, now);
                    if !rq.is_null() {
                        break;
                    }
                } else if retry.is_none() {
                    retry = Some(index);
                }
            }
        }
        if rq.is_null() {
            if let Some(index) = retry {
                for level in &s.levels {
                    level.used.set(0);
                }
                // Deliberately retry only this level, even if it has only
                // in-flight requests. Changing this is observable policy.
                rq = select(s, &s.levels[index], now);
            }
        }
        if !rq.is_null() {
            if let Some(owner) = private::<0>(rq).cast::<Level>().as_ref() {
                owner.used.set(owner.used.get().wrapping_add(1));
            }
        }
        if rq.is_null() {
            None
        } else {
            Some(view(rq))
        }
    })
}

fn update_depth(ctx: &Ctx, hctx: HardwareContext<'_>) {
    let s = state(ctx);
    s.async_depth.store(ctx.queue().depth(), Relaxed);
    // SAFETY: both init_hctx and depth_updated serialize tag updates with I/O.
    unsafe { hctx.set_min_shallow_depth(1) };
}

fn limit_depth(ctx: &Ctx, opf: u32, data: AllocData<'_>) {
    let s = state(ctx);
    // Snapshot precedes the exemption and classification checks.
    let depth = s.async_depth.load(Relaxed);
    if opf & 1 == 0 && (opf & 0xff == 0 || opf & 0x60800 != 0) {
        return;
    }
    // SAFETY: the no-request classification cannot read any bio or policy data.
    let index = unsafe { classify(None) };
    // Preserve u32 wrap, truncation to zero, and classify(NULL)'s missing L4.
    let depth = depth.wrapping_mul(s.depth_pct[index].load(Relaxed)) / 100;
    data.set_shallow_depth(depth);
}

struct CpqSysfs;

impl lunar::sysfs::ElevatorAttrs for CpqSysfs {
    fn show(
        elevator: &lunar::sysfs::Elevator,
        id: u32,
        output: &mut lunar::sysfs::SysfsBuf<'_>,
    ) -> Result<usize> {
        // SAFETY: these callbacks come exclusively from the CPQ table.
        let ctx = unsafe { Ctx::from_sysfs(elevator) };
        let s = state(ctx);
        let value = match id {
            0 | 1 => (ticks_to_ms(s.expire[id as usize].load(Relaxed) as i64 as u64)) as i32,
            2 => s.writes_starved.load(Relaxed),
            3 => s.front_merges.load(Relaxed),
            4 => s.async_depth.load(Relaxed) as i32,
            5 => s.fifo_batch.load(Relaxed),
            9 => s.log.load(Relaxed),
            6..=8 => {
                let mut values = [0; LEVELS];
                for (n, value) in values.iter_mut().enumerate() {
                    *value = match id {
                        6 => ticks_to_ms(s.aging[n].load(Relaxed)),
                        7 => s.levels[n].budget.load(Relaxed),
                        _ => s.depth_pct[n].load(Relaxed),
                    };
                }
                return output.write_fmt(format_args!(
                    "{},{},{},{},{}\n",
                    values[0], values[1], values[2], values[3], values[4]
                ));
            }
            _ => return Err(EINVAL),
        };
        output.write_fmt(format_args!("{}\n", value))
    }

    fn store(elevator: &lunar::sysfs::Elevator, id: u32, bytes: &[u8]) -> Result<usize> {
        // SAFETY: these callbacks come exclusively from the CPQ table.
        let ctx = unsafe { Ctx::from_sysfs(elevator) };
        let count = bytes.len();
        let input = lunar::parse::Input::new(bytes)?;
        let s = state(ctx);
        if (6..=8).contains(&id) {
            let mut values = [0; LEVELS];
            if lunar::parse::sscanf_u32_five(input.cstr(), &mut values) != 5
                || (id == 7 && values.contains(&0))
                || (id == 8 && values.iter().any(|value| *value > 100))
            {
                return Err(EINVAL);
            }
            if id == 7 {
                locked(ctx, || {
                    for (level, value) in s.levels.iter().zip(values) {
                        level.budget.store(value, Relaxed);
                    }
                });
            } else {
                // Deviation: atomic elements remove data races. Separate stores
                // preserve the stock mixed-generation array visibility.
                for (n, value) in values.into_iter().enumerate() {
                    if id == 6 {
                        s.aging[n].store(ms_to_ticks(value), Relaxed);
                    } else {
                        s.depth_pct[n].store(value, Relaxed);
                    }
                }
            }
            return Ok(count);
        }
        let value = lunar::parse::kstrtoint(input.cstr(), 0)?;
        match id {
            0 | 1 => s.expire[id as usize].store(ms_to_ticks(value.max(0) as u32) as i32, Relaxed),
            2 => s.writes_starved.store(value, Relaxed),
            3 => s.front_merges.store(i32::from(value > 0), Relaxed),
            4 => s.async_depth.store(value.max(1) as u32, Relaxed),
            5 => s.fifo_batch.store(value.max(0), Relaxed),
            9 => s.log.store(value.max(0), Relaxed),
            _ => return Err(EINVAL),
        }
        Ok(count)
    }
}

lunar::elevator_attrs! { static CPQ_ATTRS as "cpq_attrs" for CpqSysfs {
    read_expire: 0, write_expire: 1, writes_starved: 2, front_merges: 3,
    async_depth: 4, fifo_batch: 5, prio_aging_expire: 6, level_budget: 7,
    level_depth_pct: 8, cpq_log: 9,
} }

static WARNED_STATS: AtomicBool = AtomicBool::new(false);

fn stats(ctx: &Ctx) {
    for (index, level) in state(ctx).levels.iter().enumerate() {
        // SAFETY: the pinned FIFO heads are initialized and sampled under the same queue lock.
        let (read, write, inserted, merged, dispatched, completed) = locked(ctx, || unsafe {
            (
                !bindings::block_list_empty(level.list(1)),
                !bindings::block_list_empty(level.list(2)),
                level.inserted.load(Relaxed),
                level.merged.load(Relaxed),
                level.dispatched.load(Relaxed),
                level.completed.load(Relaxed),
            )
        });
        // SAFETY: these are snapshots, not pointers into scheduler state.
        unsafe { bindings::block_warn_fifos(read, write) };
        if inserted != completed && !WARNED_STATS.swap(true, Relaxed) {
            let mut message = [0u8; 128];
            // SAFETY: fixed integer format, exclusive bounded output and valid promoted inputs.
            unsafe {
                bindings::scnprintf(
                    message.as_mut_ptr().cast(),
                    message.len(),
                    c_str!("statistics for level %d: i %u m %u d %u c %u\n").as_char_ptr(),
                    index as i32,
                    inserted,
                    merged,
                    dispatched,
                    completed,
                );
                bindings::block_warn(message.as_ptr().cast());
            }
        }
    }
}

pub(crate) struct Ops;

// SAFETY: CPQ drains the incoming list, returns only its own requests and keeps merge reentry
// under the caller's existing lock. Request private pointers stay live until core queue drain.
unsafe impl ElevatorOps for Ops {
    type Data = QueueState;

    const RB_NEIGHBORS: bool = true;
    const SINGLE_QUEUE: bool = true;

    fn init(queue: Queue<'_>) -> Result<QueueState> {
        // SAFETY: this is the core's sleepable init_sched. The context owns the allocation.
        let state = unsafe { allocate(State::new(), bindings::GFP_KERNEL, queue.node()) };
        Ok(QueueState {
            lock: UnsafeCell::new(MaybeUninit::uninit()),
            state: state.ok_or(ENOMEM)?,
        })
    }

    fn start(ctx: &Ctx) -> Result {
        // SAFETY: this context and its state are pinned, still unpublished, and initialization
        // runs once. The disk stays live and the core serializes policy activation and teardown.
        unsafe {
            bindings::block_spin_init(ctx.data().lock.get().cast());
            for level in &state(ctx).levels {
                for list in &level.lists {
                    list_init(list.get());
                }
            }
            cgroup::POLICY.activate(ctx.queue())
        }
    }

    fn exit(ctx: &Ctx) {
        stats(ctx);
        // SAFETY: core has drained scheduler I/O and sysfs. The disk and registration remain live.
        unsafe { cgroup::POLICY.deactivate(ctx.queue()) };
    }

    fn init_hctx(ctx: &Ctx, hctx: HardwareContext<'_>, _index: u32) -> Result {
        update_depth(ctx, hctx);
        Ok(())
    }

    fn depth_updated(ctx: &Ctx, hctx: Option<HardwareContext<'_>>) {
        if let Some(hctx) = hctx {
            update_depth(ctx, hctx);
        }
    }

    fn bio_merge(ctx: &Ctx, bio: Bio<'_>, segments: u32) -> bool {
        bio_merge(ctx, bio, segments)
    }

    fn request_merge<'a>(ctx: &'a Ctx, bio: Bio<'_>) -> Option<(Request<'a>, u32)> {
        // SAFETY: this callback is only reentered through the locked bio-merge path.
        unsafe { request_merge(ctx, bio) }
    }

    fn request_merged(ctx: &Ctx, rq: Request<'_>, kind: u32) {
        // SAFETY: this callback is synchronous under CPQ's existing merge lock.
        unsafe { request_merged(ctx, rq.as_ptr(), kind) };
    }

    fn requests_merged(ctx: &Ctx, rq: Request<'_>, next: Request<'_>) {
        // SAFETY: the core retains the requests through reentry under CPQ's merge lock.
        unsafe { requests_merged(ctx, rq.as_ptr(), next.as_ptr()) };
    }

    fn limit_depth(ctx: &Ctx, flags: u32, data: AllocData<'_>) {
        limit_depth(ctx, flags, data);
    }

    extern "C" fn prepare_request(rq: Request<'_>) {
        // SAFETY: the core gives prepare exclusive access to the new request and its slots.
        unsafe {
            set_private::<0>(rq.as_ptr(), ptr::null_mut());
            set_private::<1>(rq.as_ptr(), ptr::null_mut());
        }
    }

    extern "C" fn finish_request(rq: Request<'_>) {
        // SAFETY: the prepared slot and its owner remain live under the request's queue-use pin.
        if let Some(level) = unsafe { private::<0>(rq.as_ptr()).cast::<Level>().as_ref() } {
            level.completed.fetch_add(1, Relaxed);
        }
    }

    fn insert_requests(ctx: &Ctx, list: &mut Incoming<'_>, flags: u32) {
        // SAFETY: core transfers exclusive access to the incoming list and pins its requests.
        unsafe { insert(ctx, list.as_ptr(), flags) };
    }

    fn dispatch(ctx: &Ctx) -> Option<Request<'_>> {
        dispatch(ctx)
    }

    fn has_work(ctx: &Ctx) -> bool {
        has_work(ctx)
    }
}

static ELEVATOR: Table<Ops> = Table::new();

pub(crate) fn register_elevator(module: &'static ThisModule) -> Result<Registration<Ops>> {
    // SAFETY: module init owns registration and the core pins the module until queue drain.
    // The static attribute table is the CPQ table and is retained through exit.
    unsafe {
        ELEVATOR.register(
            module,
            c_str!("cpq"),
            c_str!("cpq"),
            CPQ_ATTRS.0.as_ptr().cast_mut(),
        )
    }
}

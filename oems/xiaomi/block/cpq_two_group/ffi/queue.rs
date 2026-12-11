// SPDX-License-Identifier: GPL-2.0-only
//! Intrusive FIFO, sector cursors, merges and handoff to blk-mq.

use core::sync::atomic::{
    AtomicBool,
    Ordering::Relaxed, //
};
use lunar::bindings::request as Raw;

use super::generated::{
    blk_mq_sched_try_insert_merge,
    elv_bio_merge_ok,
    elv_rb_add,
    elv_rb_del,
    elv_rb_find,
    elv_rqhash_add,
    elv_rqhash_del, //
};
use super::*;
use crate::{
    queue::priority,
    settings::{
        AGING,
        BATCH,
        FRONT,
        STARVED, //
    }, //
};

pub(super) struct Bucket {
    heads: [UnsafeCell<bindings::list_head>; 3],
    roots: [UnsafeCell<bindings::rb_root>; 2],
    next: [Cell<*mut Raw>; 2],
    inserted: Cell<u32>,
    merged: Cell<u32>,
    dispatched: Cell<u32>,
    completed: Cell<u32>,
}

impl Bucket {
    pub(super) fn new() -> Self {
        Self {
            heads: [EMPTY_LIST; 3],
            roots: [EMPTY_TREE; 2],
            next: Default::default(),
            inserted: Cell::new(0),
            merged: Cell::new(0),
            dispatched: Cell::new(0),
            completed: Cell::new(0),
        }
    }

    pub(super) unsafe fn init_lists(&self) {
        for head in &self.heads {
            // SAFETY: Queue initialization pins these heads before any reader starts.
            unsafe { list_init(head.get()) };
        }
    }

    pub(super) fn work(&self) -> bool {
        self.heads.iter().any(|head| {
            // SAFETY: Core pins the initialized head. The C helper only samples its links.
            !unsafe { bindings::block_list_empty(head.get()) }
        })
    }

    fn active(&self) -> bool {
        self.inserted.get() != self.completed.get()
    }

    pub(super) fn complete(&self) {
        increment(&self.completed);
    }
}

static WARNED: AtomicBool = AtomicBool::new(false);

fn increment(counter: &Cell<u32>) {
    counter.set(counter.get().wrapping_add(1));
}

fn now() -> u64 {
    // SAFETY: Jiffies is a naturally aligned, permanent kernel unsigned long.
    unsafe { ptr::addr_of!(bindings::jiffies).read_volatile() as u64 }
}

pub(super) unsafe fn owner(state: &State, raw: *mut Raw) -> &Bucket {
    // SAFETY: Insert wrote an index in 0..6. The request is retained until finish.
    let index = unsafe { private::<1>(raw) } as usize;
    &state.groups[index / 3][index % 3]
}

pub(super) unsafe fn insert(ctx: &Ctx, incoming: *mut bindings::list_head, flags: u32) {
    let state = ctx.data();
    let queue = ctx.queue().as_ptr();
    loop {
        // SAFETY: Core gives this callback exclusive access to the incoming list.
        let raw = unsafe { list_first(incoming) };
        if raw.is_null() {
            break;
        }
        let free = EMPTY_LIST;
        // SAFETY: The local free list is pinned for this iteration and raw is incoming's head.
        unsafe {
            list_init(free.get());
            bindings::block_list_del_init(link(raw));
        }
        // SAFETY: The queue lock serializes new entries, the hash and synchronous merge reentry.
        state.locked(|| unsafe {
            let request = view(raw);
            let dir = (request.opf() & 1) as usize;
            let group = usize::from(background());
            let class = priority(request.bio().map_or(0, |bio| bio.ioprio()));
            let bucket = &state.groups[group][class];
            if private::<0>(raw).is_null() {
                increment(&bucket.inserted);
                set_private::<0>(raw, ptr::from_ref(state).cast_mut().cast());
            }
            set_private::<1>(raw, (group * 3 + class) as *mut _);
            state
                .outstanding
                .set(state.outstanding.get().wrapping_add(1));
            if blk_mq_sched_try_insert_merge(queue, raw, free.get()) {
                return;
            }
            bindings::block_trace_insert(raw);
            if flags & 1 != 0 {
                bindings::block_list_add(link(raw), bucket.heads[0].get(), true);
                (*raw).fifo_time = now();
            } else {
                elv_rb_add(bucket.roots[dir].get(), raw);
                if request.mergeable() {
                    elv_rqhash_add(queue, raw);
                    if (*queue).last_merge.is_null() {
                        (*queue).last_merge = raw;
                    }
                }
                (*raw).fifo_time = now().wrapping_add(state.settings.get(dir) as u64);
                bindings::block_list_add(link(raw), bucket.heads[1 + dir].get(), false);
            }
        });
        // SAFETY: All merged victims now belong to this private list. Finish can take the lock.
        unsafe {
            loop {
                let victim = list_first(free.get());
                if victim.is_null() {
                    break;
                }
                bindings::block_list_del_init(link(victim));
                bindings::blk_mq_free_request(victim);
            }
        }
    }
}

pub(super) unsafe fn find_merge<'a>(state: &'a State, bio: Bio<'_>) -> Option<(Request<'a>, u32)> {
    if state.settings.get(FRONT) == 0 {
        return None;
    }
    let dir = (bio.opf() & 1) as usize;
    let sector = bio.end_sector();
    let class = priority(bio.ioprio());
    for group in &state.groups {
        // SAFETY: The caller holds the merge lock, retaining every candidate in this root.
        unsafe {
            let raw = elv_rb_find(group[class].roots[dir].get(), sector);
            if !raw.is_null() && view(raw).sector() == sector && elv_bio_merge_ok(raw, bio.as_ptr())
            {
                let request = view(raw);
                let discard = request.opf() & 0xff == 3
                    && (*request.queue().as_ptr()).limits.max_discard_segments > 1;
                return Some((request, if discard { 3 } else { 1 }));
            }
        }
    }
    None
}

pub(super) unsafe fn reposition(state: &State, raw: *mut Raw, kind: u32) {
    // SAFETY: A front merge changes only the sector. The cached class identifies the live tree.
    unsafe {
        if kind == 1 && in_tree(raw) {
            let root = owner(state, raw).roots[(view(raw).opf() & 1) as usize].get();
            elv_rb_del(root, raw);
            elv_rb_add(root, raw);
        }
    }
}

unsafe fn successor(raw: *mut Raw) -> *mut Raw {
    // SAFETY: The caller holds the queue lock and raw is linked in its sector tree.
    unsafe {
        let node = bindings::rb_next(rb_link(raw));
        if node.is_null() {
            ptr::null_mut()
        } else {
            node_request(node)
        }
    }
}

unsafe fn remove(bucket: &Bucket, raw: *mut Raw, dispatch: bool) {
    // SAFETY: The caller owns the lock and the victim. Update all cursors before core can free it.
    unsafe {
        bindings::block_list_del_init(link(raw));
        if in_tree(raw) {
            let dir = (view(raw).opf() & 1) as usize;
            let cursor = &bucket.next[dir];
            if dispatch || cursor.get() == raw {
                cursor.set(successor(raw));
            }
            elv_rb_del(bucket.roots[dir].get(), raw);
        }
        let queue = view(raw).queue().as_ptr();
        elv_rqhash_del(queue, raw);
        if (*queue).last_merge == raw {
            (*queue).last_merge = ptr::null_mut();
        }
    }
}

pub(super) unsafe fn merged(state: &State, raw: *mut Raw, victim: *mut Raw) {
    // SAFETY: Core retains both requests. Only move between ordinary FIFOs of the same bucket.
    unsafe {
        let bucket = owner(state, victim);
        increment(&bucket.merged);
        if private::<1>(raw) == private::<1>(victim)
            && in_tree(raw)
            && in_tree(victim)
            && linked(raw)
            && linked(victim)
            && ((*victim).fifo_time.wrapping_sub((*raw).fifo_time) as i64) < 0
        {
            bindings::block_list_move(link(raw), link(victim));
            (*raw).fifo_time = (*victim).fifo_time;
        }
        remove(bucket, victim, false);
    }
}

unsafe fn select(state: &State, bucket: &Bucket, cutoff: u64) -> Option<*mut Raw> {
    // SAFETY: Every non-null head/cursor is retained by this locked bucket. Selection detaches
    // exactly one request. Failed aging attempts keep their stock batch and direction effects.
    unsafe {
        let batch = &state.batch;
        let head = list_first(bucket.heads[0].get());
        let raw = if !head.is_null() {
            head
        } else {
            let candidate = bucket.next[batch.direction.get()].get();
            if !candidate.is_null() && batch.count.get() < state.settings.get(BATCH) as u32 {
                candidate
            } else {
                let heads = [
                    list_first(bucket.heads[1].get()),
                    list_first(bucket.heads[2].get()),
                ];
                let dir = batch.choose(
                    !heads[0].is_null(),
                    !heads[1].is_null(),
                    state.settings.get(STARVED),
                )?;
                let fifo = heads[dir];
                let next = bucket.next[dir].get();
                batch.direction.set(dir);
                batch.count.set(0);
                if next.is_null() || now().wrapping_sub((*fifo).fifo_time) as i64 >= 0 {
                    fifo
                } else {
                    next
                }
            }
        };
        let dir = (view(raw).opf() & 1) as usize;
        let start = (*raw)
            .fifo_time
            .wrapping_sub(state.settings.get(dir) as u64);
        if (cutoff.wrapping_sub(start) as i64) < 0 {
            return None;
        }
        if head.is_null() {
            increment(&batch.count);
            remove(bucket, raw, true);
        } else {
            bindings::block_list_del_init(link(raw));
        }
        Some(raw)
    }
}

pub(super) unsafe fn dispatch(state: &State) -> Option<Request<'_>> {
    let group = state.select_group();
    let buckets = &state.groups[group];
    let time = now();
    let mut selected = None;
    // SAFETY: Core pins every queued request. The single queue lock spans selection through handoff.
    unsafe {
        if buckets.iter().filter(|bucket| bucket.active()).count() >= 2 {
            let cutoff = time.wrapping_sub(state.settings.get(AGING) as u64);
            selected = buckets[1..]
                .iter()
                .find_map(|bucket| select(state, bucket, cutoff));
        }
        if selected.is_none() {
            for bucket in buckets {
                selected = select(state, bucket, time);
                if selected.is_some() || bucket.active() {
                    break;
                }
            }
        }
        let raw = selected?;
        let request = view(raw);
        state
            .service
            .charge(group, (request.opf() & 1) as usize, (*raw).__data_len);
        increment(&owner(state, raw).dispatched);
        (*raw).rq_flags |= 1 << bindings::rqf_flags___RQF_STARTED;
        Some(request)
    }
}

pub(super) fn exit_stats(state: &State) {
    for (group, buckets) in state.groups.iter().enumerate() {
        for (class, bucket) in buckets.iter().enumerate() {
            // SAFETY: I/O has drained. Heads remain pinned through exit, and the warning helper
            // consumes the bounded, NUL-terminated stack message before returning.
            unsafe {
                bindings::block_warn_fifos(
                    !bindings::block_list_empty(bucket.heads[1].get()),
                    !bindings::block_list_empty(bucket.heads[2].get()),
                );
                if bucket.active() && !WARNED.swap(true, Relaxed) {
                    let mut message = [0u8; 144];
                    let name = if group == 0 { c"fore" } else { c"back" };
                    bindings::scnprintf(
                        message.as_mut_ptr().cast(),
                        message.len(),
                        c"statistics for group %s priority %d: i %u m %u d %u c %u\n"
                            .as_ptr()
                            .cast(),
                        name.as_ptr(),
                        class as i32,
                        bucket.inserted.get(),
                        bucket.merged.get(),
                        bucket.dispatched.get(),
                        bucket.completed.get(),
                    );
                    bindings::block_warn(message.as_ptr().cast());
                }
            }
        }
    }
}

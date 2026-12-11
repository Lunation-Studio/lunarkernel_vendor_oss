// SPDX-License-Identifier: GPL-2.0-only

//! The engine's rules: what a slot holds, who may change it and what is counted.
//!
//! Nothing here touches the kernel directly. The kernel side (zsmalloc, compression streams,
//! page mappings, memory cgroups, leaf memory) comes in through [`Env`] and [`Leaves`], so
//! `rustc --test` runs these modules on the host.
//!
//! Slot indexes are zram0 sectors in pages, which are the swap slot offsets.

use core::sync::atomic::{
    AtomicU64,
    Ordering::Relaxed, //
};

use extent::{
    Backing,
    Change, //
};
use gate::Gate;
use meta::{
    Entry,
    State,
    PAGE_MAX, //
};
use owner::{
    Owner,
    OwnerStat,
    Owners,
    DEPTH,
    ROOT, //
};
use slot::{
    Slot,
    Unlock, //
};
use stats::{
    add,
    inc,
    sub,
    Snapshot,
    Stats, //
};
use table::{
    Leaves,
    Table, //
};

pub(crate) mod atomic;
pub(crate) mod extent;
mod free;
pub(crate) mod gate;
mod load;
pub(crate) mod meta;
pub(crate) mod owner;
mod pick;
pub(crate) mod slot;
pub(crate) mod stats;
mod store;
pub(crate) mod table;
pub(crate) mod writeback;

/// Why an engine call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    /// No memory for an object or a table leaf; the page stays in memory.
    NoMem,
    /// The compressor failed.
    Compress,
    /// Reading the object failed: it did not decompress or the backing device failed.
    Io,
    /// The slot is past the end of the table.
    Range,
}

/// Where a store comes from, for the store counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Kswapd,
    Direct,
    /// Proactive memcg reclaim, `MADV_PAGEOUT` and the like.
    Other,
}

/// How [`Env::submit`] sent a write.
pub(crate) enum Sent<W> {
    /// The write is in flight: its end calls [`Engine::written`], on another thread.
    Queued,
    /// The write ended, waited for or failed before it went out, with this result; the caller
    /// completes it.
    Done(W, bool),
}

/// A compressed page in a compression stream.
pub(crate) struct Compressed<'a> {
    pub(crate) data: &'a [u8],
    /// The compressor, as the streams number them (4 bits).
    pub(crate) algo: u8,
}

/// The kernel side of the engine.
///
/// Every call may run with a slot locked, so none sleeps unless its documentation says so.
/// [`Env::drop_object`] and the [`Backing`] calls also run from the swap core's free
/// notification, under a spinlock.
pub(crate) trait Env {
    /// A page that the engine reads from or writes to.
    type Page: ?Sized;
    /// A memory cgroup.
    type Memcg: Clone;
    /// The extents of the backing device.
    type Disk: Backing;
    /// The write of one extent being filled.
    type Write;
    /// Pages of one extent read from the backing device.
    type Read;
    /// See [`Env::waker`].
    type Waker;
    /// A compression stream that a read holds (see [`Env::stream`]).
    type Stream;
    type Slots: Leaves<Item = Slot>;
    type Owners: Leaves<Item = Owner>;

    /// Page size in bytes: a multiple of 8, at most [`PAGE_MAX`].
    const PAGE: usize;

    /// Calls `f` with the bytes of `page` mapped.
    fn read_page<R>(&self, page: &Self::Page, f: impl FnOnce(&[u8]) -> R) -> R;

    /// Calls `f` with the bytes of `page` mapped for writing.
    fn write_page<R>(&self, page: &Self::Page, f: impl FnOnce(&mut [u8]) -> R) -> R;

    /// Compresses `src` in this CPU's stream and calls `f` with the result while the stream is
    /// held; `None` if the compressor failed.
    fn compress<R>(&self, src: &[u8], f: impl FnOnce(Option<Compressed<'_>>) -> R) -> R;

    /// The compressor that new stores use, as the streams number them.
    fn algo(&self) -> u8;

    /// Calls `f` with a stream of compressor `algo` held; `None` if there is no such
    /// compressor. May sleep, so the caller holds no slot lock and no other stream.
    fn stream<R>(&self, algo: u8, f: impl FnOnce(Option<&Self::Stream>) -> R) -> R;

    /// Copies the first `len` bytes of the object `handle` into the buffer of `stream`. Does
    /// not sleep: the caller holds a slot lock.
    fn fetch(&self, stream: &Self::Stream, handle: u64, len: usize);

    /// Decompresses the first `len` bytes of the buffer of `stream` into `page` with the
    /// compressor of `stream`; returns whether that worked. May sleep.
    fn decompress(&self, stream: &Self::Stream, len: usize, page: &Self::Page) -> bool;

    /// Compression streams.
    fn streams(&self) -> usize;

    /// The zsmalloc huge class size: objects this long or longer are stored raw.
    fn huge_class(&self) -> usize;

    /// Allocates a zsmalloc object of `len` bytes; with `wait`, the allocation may sleep and
    /// the caller holds no lock and no stream.
    fn alloc(&self, len: usize, wait: bool) -> Option<u64>;

    /// Copies `data` into the object `handle`.
    fn write_object(&self, handle: u64, data: &[u8]);

    /// Calls `f` with the first `len` bytes of the object `handle` mapped; an object that spans
    /// two pages is copied into the buffer of `stream` first. Does not sleep.
    fn read_object<R>(
        &self,
        stream: &Self::Stream,
        handle: u64,
        len: usize,
        f: impl FnOnce(&[u8]) -> R,
    ) -> R;

    /// Frees the object `handle`.
    fn drop_object(&self, handle: u64);

    /// The backing device attached to the engine, if any (acquire). It stays while the gate is
    /// entered or a slot holds an object on it: the kernel side frees it only at reset, after
    /// the gate went idle and every slot was taken out.
    fn disk(&self) -> Option<&Self::Disk>;

    /// Starts the write of extent `eid` of `disk` for objects of `owner`: its pages and room for
    /// [`extent::OBJECTS`] slots. May sleep, so the caller holds no slot lock and no stream.
    /// `None` without memory or when the disk takes no more I/O.
    fn write(&self, disk: &Self::Disk, eid: u32, owner: u16) -> Option<Self::Write>;

    /// The extent and the owner of `write`.
    fn extent_of(&self, write: &Self::Write) -> (u32, u16);

    /// Records a slot that `write` took ([`extent::taken`]); false when it has no room left.
    fn take(&self, write: &Self::Write, entry: u64) -> bool;

    /// Calls `f` with each entry that [`Env::take`] recorded for `write`, in order.
    fn each_taken(&self, write: &Self::Write, f: impl FnMut(u64));

    /// Copies `data` into the extent of `write` at byte `offset`; false if the extent has no
    /// such bytes, which only a bug can cause.
    fn fill(&self, write: &Self::Write, offset: usize, data: &[u8]) -> bool;

    /// Zeroes the extent of `write` from byte `len` on and sends it. With `sync` the write is
    /// waited for. May sleep; the caller holds no slot lock and no stream.
    fn submit(&self, write: Self::Write, len: usize, sync: bool) -> Sent<Self::Write>;

    /// Reads the pages of extent `eid` that hold bytes `offset..offset + len`, decrypted. May
    /// sleep; the caller holds no slot lock and no stream, and keeps the extent with a
    /// reference. `None` if the read failed.
    fn read(&self, disk: &Self::Disk, eid: u32, offset: usize, len: usize) -> Option<Self::Read>;

    /// Copies the bytes at `offset` of the extent, which `read` covers, into `dst`; false if
    /// `read` does not cover them, which only a bug can cause.
    fn copy(&self, read: &mut Self::Read, offset: usize, dst: &mut [u8]) -> bool;

    /// Copies `len` bytes at `offset` of the extent, which `read` covers, into the buffer of
    /// `stream`, for [`Env::decompress`]; false as [`Env::copy`] or if the buffer is too small.
    fn load(&self, stream: &Self::Stream, read: &mut Self::Read, offset: usize, len: usize)
        -> bool;

    /// Copies `len` bytes at `offset` of the extent, which `read` covers, into the object
    /// `handle`; false if it could not. Does not sleep: the caller holds a slot lock.
    fn restore(&self, read: &mut Self::Read, offset: usize, len: usize, handle: u64) -> bool;

    /// Calls `f` with the writes that it sends held back and sent together at its end.
    fn plug<R>(&self, f: impl FnOnce() -> R) -> R;

    /// An extent is packed and about to be sent; a debug build may wait here. May sleep.
    fn packed(&self);

    /// What wakes a teardown that waits for the gate; it outlives the engine.
    fn waker(&self) -> Self::Waker;

    /// The gate went idle after a stop: wakes the teardown that waits for it. The engine may be
    /// gone already, so this gets the waker alone.
    fn wake(waker: Self::Waker);

    /// The owner id this engine stored with `memcg`, if any.
    ///
    /// Ids belong to one engine. Before a new engine is set up for the device, the kernel side
    /// forgets the ids an older one stored, for example by storing an engine generation with
    /// each id and reading an id of an older generation as `None`.
    fn owner(&self, memcg: &Self::Memcg) -> Option<u16>;

    /// Stores `id` with `memcg` unless it has one, which comes back (fully ordered).
    fn attach(&self, memcg: &Self::Memcg, id: u16) -> Result<(), u16>;

    /// Clears the owner id of `memcg` if it is `id`; returns whether it was (fully ordered).
    fn detach(&self, memcg: &Self::Memcg, id: u16) -> bool;

    /// The parent of `memcg`; `None` for the root cgroup.
    fn parent(&self, memcg: &Self::Memcg) -> Option<Self::Memcg>;

    /// Whether `memcg` is online and not dying.
    ///
    /// Once false, it stays false, and [`Engine::offline`] runs only after it turned false,
    /// with a full barrier in between. In the kernel, the cgroup core sets `CSS_DYING` before
    /// an RCU grace period that ends before the offline callback. A store checks this after
    /// its fully ordered [`Env::attach`]; the barrier on the offline side pairs with that.
    fn online(&self, memcg: &Self::Memcg) -> bool;

    /// Coarse time for the age of objects; wraps.
    fn now(&self) -> u16;

    /// Whether the caller is swapoff reading slots back.
    fn swapoff(&self) -> bool;

    /// Disables preemption (nests); a slot lock is held only with preemption off.
    fn preempt_off(&self);

    /// Undoes one [`Env::preempt_off`].
    fn preempt_on(&self);

    /// Waits a moment for a lock holder.
    fn relax(&self);

    /// Lets other work run in a long scan; may sleep.
    fn resched(&self);
}

/// Engine-wide sums of the per-owner counters that [`Snapshot`] has no field for, updated
/// where the owners' are. They stay out of [`Stats`], whose every field is also one of
/// [`Snapshot`].
#[derive(Default)]
struct Totals {
    /// Reads of objects in memory.
    comp_fault: AtomicU64,
    /// Bytes of objects freed from memory, cumulative.
    comp_drop: AtomicU64,
    /// Reads from the backing device.
    wb_fault: AtomicU64,
    /// Bytes freed from the backing device, cumulative.
    wb_drop: AtomicU64,
}

/// The engine of one zram device.
pub(crate) struct Engine<E: Env> {
    env: E,
    slots: Table<E::Slots>,
    owners: Owners<E::Owners>,
    gate: Gate,
    stats: Stats,
    totals: Totals,
}

impl<E: Env> Engine<E> {
    /// Sets up the engine over a slot table and an owner table.
    pub(crate) fn new(env: E, slots: E::Slots, owners: E::Owners) -> Result<Engine<E>, Error> {
        if E::PAGE > PAGE_MAX || E::PAGE % 8 != 0 {
            return Err(Error::Range);
        }
        Ok(Engine {
            env,
            slots: Table::new(slots),
            owners: Owners::new(owners).map_err(|_| Error::NoMem)?,
            gate: Gate::new(),
            stats: Stats::default(),
            totals: Totals::default(),
        })
    }

    /// The kernel side.
    pub(crate) fn env(&self) -> &E {
        &self.env
    }

    /// The admission gate of backing-device I/O.
    pub(crate) fn gate(&self) -> &Gate {
        &self.gate
    }

    /// Counts one backing-device I/O out of the gate, waking the teardown if it was the last.
    pub(crate) fn exit(&self) {
        // The teardown may free the engine as soon as the gate is idle.
        let waker = self.env.waker();
        if self.gate.exit() {
            E::wake(waker);
        }
    }

    /// The engine's numbers.
    pub(crate) fn snapshot(&self) -> Snapshot {
        let mut snap = Snapshot {
            enabled: 1,
            comp_ctx_count: self.env.streams() as u64,
            huge_class: self.env.huge_class() as u64,
            ..Snapshot::default()
        };
        self.stats.read(&mut snap);
        snap
    }

    /// The numbers of the owner of `memcg` (the root's for `None`), with its orphans.
    pub(crate) fn owner_stat(&self, memcg: Option<&E::Memcg>) -> OwnerStat {
        let id = match memcg {
            Some(memcg) if self.env.parent(memcg).is_some() => self.env.owner(memcg),
            _ => Some(ROOT),
        };
        id.map(|id| self.owners.stat(id)).unwrap_or_default()
    }

    /// The numbers of every owner summed, in O(1): the per-owner counters that [`Snapshot`]
    /// lacks come from [`Totals`], the rest from the engine-wide counters.
    ///
    /// Relaxed counters are exact only when nothing runs; a reading taken meanwhile can catch a
    /// decrement before its increment, hence the saturating differences.
    pub(crate) fn totals(&self) -> OwnerStat {
        let stats = &self.stats;
        let totals = &self.totals;
        let wb_pages = stats.swapped_entries.load(Relaxed);
        let wb_size = stats.wb_bytes.load(Relaxed);
        OwnerStat {
            comp_pages: stats.pages.load(Relaxed).saturating_sub(wb_pages),
            comp_size: stats.compressed.load(Relaxed).saturating_sub(wb_size),
            comp_fault: totals.comp_fault.load(Relaxed),
            comp_drop: totals.comp_drop.load(Relaxed),
            wb_exts: stats.wb_extents.load(Relaxed),
            wb_pages,
            wb_size,
            wb_fault: totals.wb_fault.load(Relaxed),
            wb_drop: totals.wb_drop.load(Relaxed),
        }
    }

    /// `memcg` is going offline: its owner becomes an orphan. Runs after [`Env::online`] turned
    /// false for `memcg`, ordered as that says.
    pub(crate) fn offline(&self, memcg: &E::Memcg) {
        if let Some(id) = self.env.owner(memcg) {
            if self.env.detach(memcg, id) {
                self.owners.offline(id);
            }
        }
    }

    fn lock<'a>(&'a self, slot: &'a Slot) -> Locked<'a, E> {
        self.env.preempt_off();
        while !slot.try_lock() {
            self.env.preempt_on();
            while slot.peek().locked() {
                self.env.relax();
            }
            self.env.preempt_off();
        }
        Locked { engine: self, slot }
    }

    fn try_lock<'a>(&'a self, slot: &'a Slot) -> Option<Locked<'a, E>> {
        self.env.preempt_off();
        if slot.try_lock() {
            Some(Locked { engine: self, slot })
        } else {
            self.env.preempt_on();
            None
        }
    }

    fn unlock(&self, slot: &Slot) {
        while let Unlock::Took(entry) = slot.unlock() {
            self.drop_entry(entry);
        }
    }

    /// Frees what `entry` holds and takes it out of the counters; the slot it came from is
    /// locked or gone, so the entry is the caller's.
    fn drop_entry(&self, entry: Entry) {
        let len = entry.len as u64;
        let owner = self.owners.get(entry.owner);
        match entry.state {
            State::Empty => return,
            State::Same => sub(&self.stats.samefill_pages, 1),
            State::Pool | State::Moving => {
                self.env.drop_object(entry.handle);
                if entry.len == E::PAGE {
                    sub(&self.stats.raw_pages, 1);
                }
            }
            State::Disk => {
                self.drop_disk(entry.handle, owner);
                sub(&self.stats.swapped_entries, 1);
                sub(&self.stats.wb_bytes, len);
            }
        }
        sub(&self.stats.pages, 1);
        sub(&self.stats.compressed, len);
        if entry.state == State::Disk {
            add(&self.totals.wb_drop, len);
        } else {
            add(&self.totals.comp_drop, len);
        }
        if let Some(owner) = owner {
            if entry.state == State::Disk {
                sub(&owner.wb_pages, 1);
                sub(&owner.wb_size, len);
                add(&owner.wb_drop, len);
            } else {
                sub(&owner.comp_pages, 1);
                sub(&owner.comp_size, len);
                add(&owner.comp_drop, len);
            }
        }
        self.owners.put(entry.owner);
    }

    /// Takes the object at backing position `pos`, of `owner`, off its extent. Runs from the
    /// free notification too, under a spinlock: does not sleep.
    fn drop_disk(&self, pos: u64, owner: Option<&Owner>) {
        let Some(disk) = self.env.disk() else {
            return;
        };
        let eid = extent::eid(pos);
        if let Some(word) = disk.words().get(eid as usize) {
            self.changed(disk, eid, extent::live_down(word), owner);
        }
    }

    /// Accounts a change of extent `eid` of `disk` for `owner` and gives the extent back when
    /// the change freed it.
    fn changed(&self, disk: &E::Disk, eid: u32, change: Change, owner: Option<&Owner>) {
        if change.first {
            inc(&self.stats.wb_extents);
            if let Some(owner) = owner {
                inc(&owner.wb_exts);
            }
        }
        if change.last {
            sub(&self.stats.wb_extents, 1);
            if let Some(owner) = owner {
                sub(&owner.wb_exts, 1);
            }
        }
        if change.free {
            disk.release(eid);
        }
    }

    /// The owner to count a store of `memcg` for, with a temporary reference.
    ///
    /// A cgroup that is going offline is counted for its nearest online ancestor. Online
    /// cgroups on the way up that have no owner get one each, top down, each under its parent's.
    /// When no owner can be set up (no id left, no memory for its leaf), the root.
    fn owner_for(&self, memcg: Option<&E::Memcg>) -> u16 {
        let Some(memcg) = memcg else {
            self.owners.hold(ROOT);
            return ROOT;
        };
        // Each round sets up the owner of the highest cgroup still missing one, so there are at
        // most as many rounds as levels.
        for _ in 0..DEPTH {
            let (up, missing) = self.nearest(memcg);
            let Some((cgroup, bottom)) = missing else {
                return up;
            };
            let Some(id) = self.owners.claim(up) else {
                self.owners.put(up);
                inc(&self.stats.owner_exhausted);
                break;
            };
            match self.env.attach(&cgroup, id) {
                // An offline that ran before the attach found no owner to orphan: check again,
                // after the fully ordered attach, and undo it if so. A failed detach means an
                // offline got there and orphaned the owner itself.
                Ok(()) if self.env.online(&cgroup) || !self.env.detach(&cgroup, id) => {
                    if bottom {
                        return id;
                    }
                    // The cgroup's reference keeps it.
                    self.owners.put(id);
                }
                // Undone above, or another store attached first: drop ours.
                _ => {
                    self.owners.offline(id);
                    self.owners.put(id);
                }
            }
        }
        // The last round may have lost the attach to a store that set the owner up.
        let (up, missing) = self.nearest(memcg);
        if missing.is_none() {
            return up;
        }
        self.owners.put(up);
        self.owners.hold(ROOT);
        ROOT
    }

    /// Walks up from `memcg` to the nearest online cgroup with an owner, the root at the latest,
    /// and returns that owner with a temporary reference. Also returns the highest online
    /// cgroup below it without an owner, if any, and whether that is `memcg` itself.
    fn nearest(&self, memcg: &E::Memcg) -> (u16, Option<(E::Memcg, bool)>) {
        let mut missing = None;
        let mut memcg = memcg.clone();
        for step in 0..DEPTH {
            let Some(parent) = self.env.parent(&memcg) else {
                break;
            };
            if self.env.online(&memcg) {
                match self.env.owner(&memcg) {
                    Some(id) if self.owners.tryget(id) => {
                        // The cgroup may have gone offline after the lookup and its id gone to
                        // another cgroup: the mapping is still there only if the id is its own.
                        if self.env.owner(&memcg) == Some(id) {
                            return (id, missing);
                        }
                        self.owners.put(id);
                    }
                    // Offline since the check above.
                    Some(_) => {}
                    None => missing = Some((memcg.clone(), step == 0)),
                }
            }
            memcg = parent;
        }
        self.owners.hold(ROOT);
        (ROOT, missing)
    }
}

/// A locked slot; dropping it unlocks, doing a free that came in meanwhile.
struct Locked<'a, E: Env> {
    engine: &'a Engine<E>,
    slot: &'a Slot,
}

impl<E: Env> Locked<'_, E> {
    fn entry(&self) -> Entry {
        self.slot.entry()
    }

    /// Puts `entry` in the slot; whatever was there is the caller's.
    fn replace(&self, entry: Entry) -> Entry {
        let old = self.slot.entry();
        self.slot.set(entry);
        old
    }
}

impl<E: Env> Drop for Locked<'_, E> {
    fn drop(&mut self) {
        self.engine.unlock(self.slot);
        self.engine.env.preempt_on();
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-2.0-only

//! Writing objects of one owner back to the backing device, the end of such a write, and
//! reading them back into the pool.
//!
//! A writeback picks the owner's oldest pool objects and packs them, back to back, into
//! extents. For each extent it allocates the extent, takes the writer's reference on it and
//! lets the write in through the gate; then, with one compression stream held for its buffer
//! and each slot locked in turn, it copies every object that is still a pool object of the
//! owner and not busy into the extent and marks the slot `Moving` and busy. The stream goes
//! before the extent is sent. Each slot that a write took gets exactly one completion, under
//! its lock: a written extent turns a slot that is still `Moving` into `Disk` at its position
//! (one more live object on the extent) and frees its pool copy, a failed one makes it `Pool`
//! again, and any other entry is a later one and stays. The busy bit goes in every case. The
//! writer's reference goes after the last slot, so the extent cannot be given back while its
//! objects are turned live one by one, then the write leaves the gate.
//!
//! The caller of [`Engine::writeback`] and [`Engine::readback`] holds the gate for the whole
//! call, so the backing device and the slot table stay; a stopped gate ends a writeback at the
//! next extent and a readback at its next extent read, so a teardown does not wait for the rest
//! of either. A readback that ends early still drops every pin it took.
//!
//! A readback works in batches of at most [`BATCH`] extents: a walk over the extent words, on
//! from where the batch before stopped, finds the owner's extents with live objects by the
//! owner their word names and pins each, each is read once, whole, and a scan of the slot table
//! puts every object of the owner that is still on one of them back into the pool (each slot
//! checked again under its lock). So a call reads each extent at most once, a batch that
//! restores nothing does not end it while later extents remain, a batch reads at most
//! [`BATCH`] extents' pages at once, and a scan of the table serves a whole batch.
//!
//! Only the owner's own objects are picked: those of its orphans (the owners of its offline
//! children) stay, so a writeback sized by numbers that include them may write less.

use super::extent::{
    self,
    Backing,
    SIZE, //
};
use super::meta::{
    Entry,
    State, //
};
use super::owner::ROOT;
use super::stats::{
    add,
    inc,
    sub, //
};
use super::{
    Engine,
    Env,
    Sent, //
};

/// Slots that a pick hands over before they are packed.
const CANDIDATES: usize = 64;

/// Extents that one readback pass reads.
pub(crate) const BATCH: usize = 32;

/// Extent words that a readback walks between two chances to reschedule.
const WORDS_PER_RESCHED: usize = 1024;

/// What a writeback did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wrote {
    /// Bytes of objects in extents that were sent (and, waited for, written).
    pub(crate) bytes: u64,
    /// Bytes of I/O: a whole extent for each extent sent.
    pub(crate) io: u64,
}

/// What packing one slot did.
enum Pack {
    Fit,
    Skip,
    /// The extent has no room for it.
    Full,
    /// It could not be copied into the extent, which only a bug can cause: the extent fails
    /// as a write error.
    Broken,
}

/// The extent being filled.
struct Open<W> {
    write: W,
    eid: u32,
    used: usize,
}

/// One writeback.
struct Packer<'a, E: Env, S: FnMut() -> bool> {
    engine: &'a Engine<E>,
    disk: &'a E::Disk,
    id: u16,
    bytes: u64,
    sync: bool,
    stop: S,
    open: Option<Open<E::Write>>,
    wrote: Wrote,
    done: bool,
    /// An extent was sent since `stop` was last asked: the next attempt, even one that finds
    /// nothing to pick, asks it first while bytes remain.
    due: bool,
}

impl<E: Env, S: FnMut() -> bool> Packer<'_, E, S> {
    /// Packs the slots of `indexes` into extents, opening and sending them as they fill.
    fn pack_all(&mut self, indexes: &[usize]) {
        let mut at = 0;
        while at < indexes.len() && !self.done {
            if self.open.is_none() && !self.open_next() {
                break;
            }
            let Some(open) = self.open.as_mut() else {
                break;
            };
            let engine = self.engine;
            let env = &engine.env;
            let id = self.id;
            // The stream only lends its buffer to objects that span two pool pages.
            let packed = env.stream(env.algo(), |stream| {
                let stream = stream?;
                let mut i = at;
                while i < indexes.len() {
                    match engine.pack_slot(stream, open, id, indexes[i]) {
                        Pack::Fit | Pack::Skip => i += 1,
                        end => return Some((i, end)),
                    }
                }
                Some((i, Pack::Fit))
            });
            let Some((next, end)) = packed else {
                self.done = true;
                break;
            };
            at = next;
            match end {
                Pack::Full => self.close(),
                Pack::Broken => self.fail(),
                Pack::Fit | Pack::Skip => {}
            }
        }
    }

    /// Opens the next extent, unless the bytes are written, the caller asks to stop (asked
    /// only while bytes remain), the gate is stopped or the disk is full.
    fn open_next(&mut self) -> bool {
        let engine = self.engine;
        if self.wrote.bytes >= self.bytes || self.asked_stop() || !engine.gate.enter() {
            self.done = true;
            return false;
        }
        let words = self.disk.words();
        let Some(eid) = self.disk.alloc() else {
            engine.exit();
            self.done = true;
            return false;
        };
        let Some(word) = words.get(eid as usize) else {
            self.disk.release(eid);
            engine.exit();
            self.done = true;
            return false;
        };
        if !extent::start(word, self.id) {
            // A free extent with a word: leave it taken for good rather than share it.
            engine.exit();
            self.done = true;
            return false;
        }
        let Some(write) = engine.env.write(self.disk, eid, self.id) else {
            engine.changed(self.disk, eid, extent::put(word), None);
            engine.exit();
            self.done = true;
            return false;
        };
        self.open = Some(Open {
            write,
            eid,
            used: 0,
        });
        true
    }

    /// Sends the open extent; one that holds nothing is given back unwritten.
    fn close(&mut self) {
        let Some(Open { write, eid, used }) = self.open.take() else {
            return;
        };
        let engine = self.engine;
        if used == 0 {
            drop(write);
            if let Some(word) = self.disk.words().get(eid as usize) {
                engine.changed(self.disk, eid, extent::put(word), None);
            }
            engine.exit();
            return;
        }
        engine.env.packed();
        match engine.env.submit(write, used, self.sync) {
            Sent::Queued => self.count(used),
            Sent::Done(write, ok) => {
                engine.written(&write, ok);
                // The caller's own entry keeps the gate: the write may drop after the exit.
                drop(write);
                if ok {
                    self.count(used);
                } else {
                    self.done = true;
                }
            }
        }
    }

    /// Ends the open extent as a failed write, unsent: its slots go back to the pool, the
    /// extent is given back and the writeback ends.
    fn fail(&mut self) {
        self.done = true;
        if let Some(Open { write, .. }) = self.open.take() {
            self.engine.written(&write, false);
            drop(write);
        }
    }

    fn count(&mut self, used: usize) {
        self.wrote.bytes += used as u64;
        self.wrote.io += SIZE as u64;
        self.due = true;
    }

    /// Asks `stop` if an extent was sent since it was last asked: once at the head of each
    /// attempt, as the zgroup writeback does before each extent.
    fn asked_stop(&mut self) -> bool {
        if !self.due {
            return false;
        }
        self.due = false;
        (self.stop)()
    }
}

impl<E: Env> Engine<E> {
    /// Writes up to about `bytes` of the oldest pool objects of `memcg`'s owner (the root's for
    /// `None`) to the backing device; `sync` waits for each extent. `stop` is asked once at the
    /// head of each extent attempt while bytes remain, before its objects are picked: the first
    /// one, each one after an extent was sent, and the one that then finds nothing more to pick;
    /// a writeback of a cgroup with no owner or nothing to pick asks it once. It ends the
    /// writeback when it returns true; once the bytes are written it is not asked. One writeback
    /// per owner runs at a time: another one at the same time writes nothing and does not ask
    /// `stop`.
    ///
    /// The caller entered the gate and holds it for the call. Process context; sleeps.
    pub(crate) fn writeback(
        &self,
        memcg: Option<&E::Memcg>,
        bytes: u64,
        sync: bool,
        mut stop: impl FnMut() -> bool,
    ) -> Wrote {
        let Some(disk) = self.env.disk() else {
            return Wrote::default();
        };
        let Some(id) = self.owner_ref(memcg) else {
            // Nothing to write; the attempt still takes a stop request.
            if bytes != 0 {
                stop();
            }
            return Wrote::default();
        };
        let mut wrote = Wrote::default();
        if self.owners.busy(id) {
            let mut packer = Packer {
                engine: self,
                disk,
                id,
                bytes,
                sync,
                stop,
                open: None,
                wrote,
                done: false,
                due: true,
            };
            let mut run = move || {
                if packer.wrote.bytes >= bytes || packer.asked_stop() {
                    return packer.wrote;
                }
                let mut candidates = [0usize; CANDIDATES];
                let mut count = 0;
                self.pick(id, bytes, |index| {
                    candidates[count] = index;
                    count += 1;
                    if count == CANDIDATES {
                        packer.pack_all(&candidates);
                        count = 0;
                    }
                    !packer.done
                });
                packer.pack_all(&candidates[..count]);
                packer.close();
                // Bytes remain and nothing more is picked: the attempt at the next extent
                // still takes a stop request.
                if !packer.done && packer.wrote.bytes < bytes {
                    packer.asked_stop();
                }
                packer.wrote
            };
            wrote = if sync { run() } else { self.env.plug(run) };
            self.owners.idle(id);
        }
        self.owners.put(id);
        wrote
    }

    /// Packs slot `index` into `open` if it still holds a pool object of owner `id` that no
    /// writeback holds, with `stream` held for the copy.
    fn pack_slot(
        &self,
        stream: &E::Stream,
        open: &mut Open<E::Write>,
        id: u16,
        index: usize,
    ) -> Pack {
        let Some(slot) = self.slots.get(index) else {
            return Pack::Skip;
        };
        let lock = self.lock(slot);
        let entry = lock.entry();
        // The pick read the slot without the lock: it may hold another object by now.
        if entry.state != State::Pool || slot.peek().busy() || entry.owner != id {
            return Pack::Skip;
        }
        if open.used + entry.len > SIZE {
            return Pack::Full;
        }
        let env = &self.env;
        // Copied before the write records the slot, so that each slot the write took is one it
        // turned `Moving` and busy.
        let filled = env.read_object(stream, entry.handle, entry.len, |src| {
            env.fill(&open.write, open.used, src)
        });
        if !filled {
            return Pack::Broken;
        }
        if !env.take(&open.write, extent::taken(index, open.used)) {
            return Pack::Full;
        }
        lock.replace(Entry {
            state: State::Moving,
            ..entry
        });
        slot.set_busy(true);
        open.used += entry.len;
        Pack::Fit
    }

    /// The write of an extent ended, `ok` or not: each slot it took gets its completion, the
    /// writer's reference on the extent goes and the write leaves the gate. Called once for
    /// each write that went out or failed, in process context; may sleep.
    pub(crate) fn written(&self, write: &E::Write, ok: bool) {
        let (eid, _) = self.env.extent_of(write);
        // The write holds the gate, so the disk is still attached.
        if let Some(disk) = self.env.disk() {
            if let Some(word) = disk.words().get(eid as usize) {
                self.env.each_taken(write, |taken| {
                    let (index, offset) = extent::untake(taken);
                    self.complete(disk, eid, index, offset, ok);
                });
                self.changed(disk, eid, extent::put(word), None);
            }
        }
        self.exit();
    }

    /// The one completion of slot `index`, which a write of extent `eid` took with its object at
    /// `offset`.
    fn complete(&self, disk: &E::Disk, eid: u32, index: usize, offset: usize, ok: bool) {
        let Some(slot) = self.slots.get(index) else {
            return;
        };
        let lock = self.lock(slot);
        let entry = lock.entry();
        if entry.state == State::Moving {
            if ok {
                let owner = self.owners.get(entry.owner);
                if let Some(word) = disk.words().get(eid as usize) {
                    self.changed(disk, eid, extent::live_up(word), owner);
                }
                lock.replace(Entry {
                    state: State::Disk,
                    handle: extent::position(eid, offset),
                    ..entry
                });
                self.env.drop_object(entry.handle);
                // Counted before the unlock, which may free the entry at once.
                let len = entry.len as u64;
                if entry.len == E::PAGE {
                    sub(&self.stats.raw_pages, 1);
                }
                inc(&self.stats.swapped_entries);
                add(&self.stats.wb_bytes, len);
                if let Some(owner) = owner {
                    sub(&owner.comp_pages, 1);
                    sub(&owner.comp_size, len);
                    inc(&owner.wb_pages);
                    add(&owner.wb_size, len);
                }
            } else {
                lock.replace(Entry {
                    state: State::Pool,
                    ..entry
                });
            }
        }
        slot.set_busy(false);
        drop(lock);
    }

    /// Reads objects of `memcg`'s owner (the root's for `None`) back from the backing device
    /// into the pool until about `bytes` are read, counting a whole extent for each extent read;
    /// returns the bytes read. An object for which no pool memory can be had without sleeping
    /// stays on the device. A stopped gate ends the call before its next extent read.
    ///
    /// The caller entered the gate and holds it for the call. Process context; sleeps.
    pub(crate) fn readback(&self, memcg: Option<&E::Memcg>, bytes: u64) -> u64 {
        let Some(disk) = self.env.disk() else {
            return 0;
        };
        let Some(id) = self.owner_ref(memcg) else {
            return 0;
        };
        let mut read = 0;
        // The next extent to look at: no batch looks at an extent again.
        let mut next = 0;
        // A teardown waits for this call: no new batch once the gate is stopped.
        while read < bytes && !self.gate.stopped() {
            let want = BATCH.min((bytes - read).div_ceil(SIZE as u64) as usize);
            let mut eids = [0u32; BATCH];
            let count = self.collect(disk, id, &mut next, &mut eids[..want]);
            if count == 0 {
                break;
            }
            let eids = &eids[..count];
            let mut reads: [Option<E::Read>; BATCH] = core::array::from_fn(|_| None);
            for (eid, slot) in eids.iter().zip(reads.iter_mut()) {
                // Nor a new read: the extents left stay unread and their pins go below.
                if self.gate.stopped() {
                    break;
                }
                *slot = self.env.read(disk, *eid, 0, SIZE);
                if slot.is_some() {
                    read += SIZE as u64;
                }
            }
            // A stop before the first read leaves nothing to restore: skip the scan.
            if reads[..count].iter().any(Option::is_some) {
                self.restore_batch(disk, id, eids, &mut reads[..count]);
            }
            drop(reads);
            for &eid in eids {
                if let Some(word) = disk.words().get(eid as usize) {
                    self.changed(disk, eid, extent::put(word), None);
                }
            }
        }
        self.owners.put(id);
        read
    }

    /// Pins up to `eids.len()` extents of owner `id` with live objects, walking the extent words
    /// from `*next` on, and moves `*next` past the last word looked at; returns how many.
    fn collect(&self, disk: &E::Disk, id: u16, next: &mut usize, eids: &mut [u32]) -> usize {
        let mut count = 0;
        for (eid, word) in disk.words().iter().enumerate().skip(*next) {
            if count == eids.len() {
                break;
            }
            let Ok(at) = u32::try_from(eid) else {
                break;
            };
            *next = eid + 1;
            if *next % WORDS_PER_RESCHED == 0 {
                self.env.resched();
            }
            if extent::get_of(word, id) {
                eids[count] = at;
                count += 1;
            }
        }
        count
    }

    /// Puts each object of owner `id` that is still on one of `eids` back into the pool, from
    /// the read of its extent in `reads` (the same order), in one scan.
    fn restore_batch(&self, disk: &E::Disk, id: u16, eids: &[u32], reads: &mut [Option<E::Read>]) {
        self.slots.each_leaf(|_, leaf| {
            for slot in leaf {
                let meta = slot.peek();
                if meta.state() != State::Disk || meta.owner() != id {
                    continue;
                }
                let hint = extent::eid(slot.peek_handle());
                let Some(at) = eids.iter().position(|&eid| eid == hint) else {
                    continue;
                };
                let Some(read) = reads[at].as_mut() else {
                    continue;
                };
                let lock = self.lock(slot);
                let entry = lock.entry();
                let eid = eids[at];
                if entry.state != State::Disk
                    || entry.owner != id
                    || extent::eid(entry.handle) != eid
                {
                    continue;
                }
                let Some(handle) = self.env.alloc(entry.len, false) else {
                    continue;
                };
                let env = &self.env;
                if !env.restore(read, extent::offset(entry.handle), entry.len, handle) {
                    env.drop_object(handle);
                    continue;
                }
                lock.replace(Entry {
                    state: State::Pool,
                    handle,
                    age: env.now(),
                    ..entry
                });
                let owner = self.owners.get(entry.owner);
                if let Some(word) = disk.words().get(eid as usize) {
                    self.changed(disk, eid, extent::live_down(word), owner);
                }
                let len = entry.len as u64;
                if entry.len == E::PAGE {
                    inc(&self.stats.raw_pages);
                }
                sub(&self.stats.swapped_entries, 1);
                sub(&self.stats.wb_bytes, len);
                if let Some(owner) = owner {
                    sub(&owner.wb_pages, 1);
                    sub(&owner.wb_size, len);
                    inc(&owner.comp_pages);
                    add(&owner.comp_size, len);
                }
                drop(lock);
            }
            self.env.resched();
            true
        });
    }

    /// The owner of `memcg` (the root's for `None` and the root cgroup) with a temporary
    /// reference; `None` when the cgroup has none or is going offline. Sets nothing up.
    fn owner_ref(&self, memcg: Option<&E::Memcg>) -> Option<u16> {
        let memcg = memcg.filter(|memcg| self.env.parent(memcg).is_some());
        let id = match memcg {
            Some(memcg) => self.env.owner(memcg)?,
            None => ROOT,
        };
        if !self.owners.tryget(id) {
            return None;
        }
        // The cgroup may have gone offline after the lookup and its id gone to another cgroup.
        if memcg.is_some_and(|memcg| self.env.owner(memcg) != Some(id)) {
            self.owners.put(id);
            return None;
        }
        Some(id)
    }
}

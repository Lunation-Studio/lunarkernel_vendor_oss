// SPDX-License-Identifier: GPL-2.0-only

//! Reading slots back.
//!
//! Each read takes a snapshot of the entry under the slot lock: the engine's own works (picking
//! for writeback, prefetch) can change a slot while the swap core reads it, which the swap
//! core's own exclusion does not cover. A compressed pool object is copied into the stream's
//! buffer under the lock and decompressed after it, as decompressing may sleep; a raw one is
//! copied into the page under the lock. An object that a writeback is copying out is read from
//! its pool copy; an object on the backing device is pinned under the lock and read after it,
//! inside the gate, so a teardown waits for it.
//!
//! A page is zeroed before an object is decompressed into it: some decompressors accept a
//! stream that ends early and leave the rest of the page as it was, and objects that came
//! from the backing device (read for a fault, or put back into the pool by a readback) are
//! only as trustworthy as the device. Lengths and offsets always come from the slot.
//!
//! Getting a compression stream may sleep, and a slot lock is held with preemption off, so a
//! read takes the stream first: that of the compressor new stores use. If the entry turns out
//! to be another compressor's, the read drops the lock and the stream and tries again with
//! that compressor's stream.

use super::extent::{
    self,
    Backing, //
};
use super::meta::{
    Entry,
    State, //
};
use super::slot::Slot;
use super::stats::inc;
use super::{
    Engine,
    Env,
    Error, //
};

/// How a read under the slot lock ended.
enum Got<'a, E: Env> {
    Done(Result<(), Error>),
    /// The entry is of this other compressor: try again with its stream.
    Other(u8),
    /// The entry is on the backing device, pinned and let in through the gate.
    Disk(Pin<'a, E>, Entry),
}

/// A reference on an extent with a live object that a read pins under the slot lock; dropping
/// it drops the reference, which gives the extent back if it was the last use.
pub(crate) struct Pin<'a, E: Env> {
    engine: &'a Engine<E>,
    disk: &'a E::Disk,
    eid: u32,
}

impl<E: Env> Drop for Pin<'_, E> {
    fn drop(&mut self) {
        if let Some(word) = self.disk.words().get(self.eid as usize) {
            let change = extent::put(word);
            self.engine.changed(self.disk, self.eid, change, None);
        }
    }
}

impl<E: Env> Engine<E> {
    /// Reads slot `index` into `page`; a slot never stored reads as zeroes.
    pub(crate) fn load(&self, index: usize, page: &E::Page) -> Result<(), Error> {
        let swapoff = self.env.swapoff();
        let result = self.get(index, page, swapoff);
        if swapoff {
            inc(&self.stats.swapoff_entries);
            if result.is_err() {
                inc(&self.stats.swapoff_fail);
            }
        }
        result
    }

    fn get(&self, index: usize, page: &E::Page, swapoff: bool) -> Result<(), Error> {
        if index >= self.slots.len() {
            return Err(Error::Range);
        }
        let Some(slot) = self.slots.get(index) else {
            self.fill(page, 0);
            return Ok(());
        };
        let mut algo = self.env.algo();
        // An entry's compressor changes only with a new store, so this ends unless stores keep
        // switching compressors under the read.
        loop {
            let got = self.env.stream(algo, |stream| match stream {
                Some(stream) => self.get_with(slot, page, stream, algo),
                None => {
                    inc(&self.stats.decompress_fail);
                    Got::Done(Err(Error::Io))
                }
            });
            match got {
                Got::Done(result) => return result,
                Got::Other(other) => algo = other,
                Got::Disk(pin, entry) => return self.read_disk(pin, entry, page, swapoff),
            }
        }
    }

    /// Reads the slot with a stream of compressor `algo` held.
    fn get_with(&self, slot: &Slot, page: &E::Page, stream: &E::Stream, algo: u8) -> Got<'_, E> {
        let lock = self.lock(slot);
        let entry = lock.entry();
        let owner = self.owners.get(entry.owner);
        match entry.state {
            State::Empty => {
                drop(lock);
                self.fill(page, 0);
                Got::Done(Ok(()))
            }
            State::Same => {
                if let Some(owner) = owner {
                    inc(&owner.comp_fault);
                }
                inc(&self.totals.comp_fault);
                drop(lock);
                self.fill(page, entry.handle);
                Got::Done(Ok(()))
            }
            State::Pool | State::Moving if entry.len != E::PAGE && entry.algo != algo => {
                Got::Other(entry.algo)
            }
            State::Pool | State::Moving => {
                if let Some(owner) = owner {
                    inc(&owner.comp_fault);
                }
                inc(&self.totals.comp_fault);
                let env = &self.env;
                let done = if entry.len == E::PAGE {
                    let done = env.read_object(stream, entry.handle, entry.len, |src| {
                        env.write_page(page, |dst| {
                            let len = src.len().min(dst.len());
                            dst[..len].copy_from_slice(&src[..len]);
                            len == dst.len()
                        })
                    });
                    drop(lock);
                    done
                } else {
                    env.fetch(stream, entry.handle, entry.len);
                    drop(lock);
                    self.fill(page, 0);
                    env.decompress(stream, entry.len, page)
                };
                if done {
                    Got::Done(Ok(()))
                } else {
                    inc(&self.stats.decompress_fail);
                    Got::Done(Err(Error::Io))
                }
            }
            State::Disk => {
                if !self.gate.enter() {
                    drop(lock);
                    inc(&self.stats.swapped_read_error);
                    return Got::Done(Err(Error::Io));
                }
                let Some(pin) = self.pin(entry.handle) else {
                    drop(lock);
                    self.exit();
                    inc(&self.stats.swapped_read_error);
                    return Got::Done(Err(Error::Io));
                };
                if let Some(owner) = owner {
                    inc(&owner.wb_fault);
                }
                inc(&self.totals.wb_fault);
                drop(lock);
                Got::Disk(pin, entry)
            }
        }
    }

    /// Pins the extent of the live object at position `pos` for a read that the gate let in;
    /// the caller holds the object's slot lock. `None` when no disk is attached or the extent
    /// has too many readers.
    fn pin(&self, pos: u64) -> Option<Pin<'_, E>> {
        let disk = self.env.disk()?;
        let eid = extent::eid(pos);
        let word = disk.words().get(eid as usize)?;
        // Made only once the reference is taken: a pin's drop puts one back.
        if !extent::get(word) {
            return None;
        }
        Some(Pin {
            engine: self,
            disk,
            eid,
        })
    }

    /// Reads a pinned object of the backing device, inside the gate, with no lock and no
    /// stream held: the pages that hold it, then the pin goes and the object is decompressed.
    fn read_disk(
        &self,
        pin: Pin<'_, E>,
        entry: Entry,
        page: &E::Page,
        swapoff: bool,
    ) -> Result<(), Error> {
        inc(&self.stats.swapped_read_io);
        if swapoff {
            inc(&self.stats.swapoff_read_io);
        }
        let offset = extent::offset(entry.handle);
        let read = self.env.read(pin.disk, pin.eid, offset, entry.len);
        drop(pin);
        let done = read.is_some_and(|mut read| self.decode(&mut read, offset, &entry, page));
        self.exit();
        if done {
            Ok(())
        } else {
            inc(&self.stats.swapped_read_error);
            Err(Error::Io)
        }
    }

    /// Puts the object `entry` at `offset` of `read` into `page`: copied if raw, else
    /// decompressed into the page zeroed first. False when it cannot, a read that does not
    /// cover the object included, so that the fault fails as an I/O error.
    fn decode(&self, read: &mut E::Read, offset: usize, entry: &Entry, page: &E::Page) -> bool {
        let env = &self.env;
        if entry.len == E::PAGE {
            return env.write_page(page, |dst| env.copy(read, offset, dst));
        }
        self.fill(page, 0);
        env.stream(entry.algo, |stream| {
            let Some(stream) = stream else {
                return false;
            };
            env.load(stream, read, offset, entry.len) && env.decompress(stream, entry.len, page)
        })
    }

    /// Fills `page` with `word` repeated.
    fn fill(&self, page: &E::Page, word: u64) {
        let bytes = word.to_ne_bytes();
        self.env.write_page(page, |dst| {
            for chunk in dst.chunks_exact_mut(8) {
                chunk.copy_from_slice(&bytes);
            }
        });
    }
}

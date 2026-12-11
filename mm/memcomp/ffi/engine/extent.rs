// SPDX-License-Identifier: GPL-2.0-only

//! The backing device of the engine: the disk that the zram OEM layer hands over, a word for
//! each of its extents, and the I/O of extent writes and reads through `lunar::block::extent`.
//!
//! The disk, its key and its cipher are the caller's, set up in its ioctl from the caller's
//! task; the engine takes its own reference and uses the disk as it is: the core encrypts and
//! decrypts every page with the disk's cipher (the IV or DUN of a page of a partial read is
//! that of the full write) and never falls back to plain text.
//!
//! A write's [`Owner`] ends it on the lunar write workqueue: [`Owner::done`] tells the engine,
//! which may sleep there, and [`Owner::end_io`] does nothing. An `Io` is dropped in process
//! context or in `done`. Reads are waited for, so their owner hears nothing.

use core::sync::atomic::{
    AtomicPtr,
    AtomicU64,
    AtomicUsize,
    Ordering::{
        Acquire,
        Relaxed,
        Release, //
    }, //
};

use lunar::block::extent::{
    self,
    Disk,
    Io,
    Owner,
    PAGES, //
};
use lunar::block::io::{
    with_plug,
    Op, //
};
use lunar::mm::noio;
use lunar::prelude::*;
use lunar::sync::Arc;

use crate::engine::extent::{
    Backing as Extents,
    OBJECTS,
    SIZE, //
};
use crate::engine::Sent;
use crate::ffi::{
    Zram0,
    PAGE, //
};

// Positions in the slots are made with the engine's extent size.
const _: () = assert!(extent::SIZE == SIZE && PAGES * PAGE == SIZE);

/// An extent write being filled.
pub(crate) type Write = Arc<Io<WriteOwner>>;

/// The backing device and the word of each of its extents: one allocation, published whole.
pub(crate) struct Backing {
    disk: Arc<Disk>,
    words: KVVec<AtomicU64>,
}

impl Backing {
    /// The backing state over `disk`, with every extent free; `EINVAL` for a disk without
    /// extents.
    fn new(disk: Arc<Disk>) -> Result<KBox<Backing>> {
        let extents = disk.extents() as usize;
        if extents == 0 {
            return Err(EINVAL);
        }
        let mut words = KVVec::with_capacity(extents, GFP_KERNEL)?;
        for _ in 0..extents {
            words.push(AtomicU64::new(0), GFP_KERNEL)?;
        }
        Ok(KBox::new(Backing { disk, words }, GFP_KERNEL)?)
    }
}

impl Extents for Backing {
    fn words(&self) -> &[AtomicU64] {
        &self.words
    }

    fn alloc(&self) -> Option<u32> {
        self.disk.alloc()
    }

    fn release(&self, eid: u32) {
        self.disk.release(eid);
    }
}

/// Where the backing state is published: null until the disk is attached and after reset.
pub(crate) struct Published {
    backing: AtomicPtr<Backing>,
}

impl Published {
    pub(crate) const fn new() -> Published {
        Published {
            backing: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// The published backing state.
    pub(crate) fn get(&self) -> Option<&Backing> {
        let backing = self.backing.load(Acquire);
        // SAFETY: a published backing state stays until take(), which reset runs after the gate
        // went idle and every slot was taken out, when nothing reads it any more.
        unsafe { backing.as_ref() }
    }

    /// Publishes the backing state over `disk`, once; returns its extents. `EBUSY` if a disk
    /// is attached already. Process context.
    pub(crate) fn attach(&self, disk: Arc<Disk>) -> Result<u32> {
        if !self.backing.load(Relaxed).is_null() {
            return Err(EBUSY);
        }
        let extents = disk.extents();
        let backing = KBox::into_raw(Backing::new(disk)?);
        // Release: the words and the disk reference are set before anyone sees them.
        if let Err(_lost) =
            self.backing
                .compare_exchange(core::ptr::null_mut(), backing, Release, Relaxed)
        {
            // SAFETY: never published, so this path owns it.
            drop(unsafe { KBox::from_raw(backing) });
            return Err(EBUSY);
        }
        Ok(extents)
    }

    /// Takes the backing state off and frees it, dropping the engine's disk reference once no
    /// I/O holds the disk. Process context, at reset, holding no ticket: the gate is idle and
    /// the slots are taken out, but the last writes may still be dropping their `Io`.
    pub(crate) fn take(&self) {
        let backing = self.backing.swap(core::ptr::null_mut(), Acquire);
        if !backing.is_null() {
            // SAFETY: published by attach() from KBox::into_raw(); nothing reads it any more.
            let backing = unsafe { KBox::from_raw(backing) };
            backing
                .disk
                .drain(|n| pr_warn!("zram0 reset waits for {} backing-device I/Os\n", n));
            drop(backing);
        }
    }
}

/// The owner of the I/O of an extent write: the engine to tell at its end, and the slots the
/// write took.
pub(crate) struct WriteOwner {
    /// The engine to tell. Not truly 'static: valid until reset frees the engine, which it does
    /// only after the gate went idle (each write holds it until `written()` returns) and
    /// `Published::take()` drained the disk (the last `Io`, and this owner with it, has
    /// dropped). So an `Io` of this owner must never outlive that drain, for example kept in a
    /// pool across reset.
    engine: &'static Zram0,
    eid: u32,
    owner: u16,
    count: AtomicUsize,
    taken: KVVec<AtomicU64>,
}

impl Owner for WriteOwner {
    fn done(io: Arc<Io<Self>>, result: Result) {
        crate::ffi::done_delay();
        let engine = io.owner().engine;
        // The write holds the engine's gate until written() returns, so the engine is there.
        engine.written(&io, result.is_ok());
    }
}

/// The owner of the I/O of a read, which is waited for.
pub(crate) struct ReadOwner;

impl Owner for ReadOwner {
    fn done(_io: Arc<Io<Self>>, _result: Result) {}
}

/// The decrypted pages of an extent read; a read of a whole extent also has a page to put an
/// object together for the pool.
pub(crate) struct Read {
    io: Arc<Io<ReadOwner>>,
    buffer: KVec<u8>,
}

/// Starts the write of extent `eid` for `engine`: a ticket of the disk, the pages of the whole
/// extent and room for the slots. May sleep. The write keeps `engine` under the contract of
/// [`WriteOwner`]'s field: until reset drains the disk.
pub(crate) fn write(
    engine: &'static Zram0,
    backing: &Backing,
    eid: u32,
    owner: u16,
) -> Option<Write> {
    let ticket = backing.disk.enter()?;
    let taken = noio(|| -> Result<KVVec<AtomicU64>> {
        let mut taken = KVVec::with_capacity(OBJECTS, GFP_KERNEL)?;
        for _ in 0..OBJECTS {
            taken.push(AtomicU64::new(0), GFP_KERNEL)?;
        }
        Ok(taken)
    })
    .ok()?;
    let owner = WriteOwner {
        engine,
        eid,
        owner,
        count: AtomicUsize::new(0),
        taken,
    };
    Io::new(&backing.disk, ticket, eid, 0, PAGES, None, owner).ok()
}

/// The extent and owner of a write.
pub(crate) fn extent_of(write: &Write) -> (u32, u16) {
    (write.owner().eid, write.owner().owner)
}

/// Records a slot that the write took; only the packing thread adds to a write.
pub(crate) fn take(write: &Write, entry: u64) -> bool {
    let owner = write.owner();
    let count = owner.count.load(Relaxed);
    let Some(slot) = owner.taken.get(count) else {
        return false;
    };
    slot.store(entry, Relaxed);
    owner.count.store(count + 1, Relaxed);
    true
}

/// Calls `f` with each slot the write took. The bio's completion orders the packing before.
pub(crate) fn each_taken(write: &Write, mut f: impl FnMut(u64)) {
    let owner = write.owner();
    let count = owner.count.load(Relaxed);
    for slot in owner.taken.iter().take(count) {
        f(slot.load(Relaxed));
    }
}

/// Copies an object into the extent; false, with a warning, past its end, which the engine's
/// packing rules out: the engine then fails the extent as a write error.
pub(crate) fn fill(write: &Write, offset: usize, data: &[u8]) -> bool {
    let done = write.write_at(offset, data).is_ok();
    if !done {
        pr_warn!("an object packed past its extent\n");
    }
    done
}

/// Zeroes the tail of the extent, encrypts it (soft cipher) and sends it.
pub(crate) fn submit(write: Write, len: usize, sync: bool) -> Sent<Write> {
    let sent = write.zero_from(len).and_then(|()| {
        let prepared = write.prepare(Op::Write)?;
        if sync {
            prepared.wait()
        } else {
            prepared.submit()
        }
    });
    match sent {
        Ok(()) if !sync => Sent::Queued,
        _ => Sent::Done(write, sent.is_ok()),
    }
}

/// Reads the pages of extent `eid` that hold bytes `offset..offset + len` and decrypts them.
/// May sleep.
pub(crate) fn read(backing: &Backing, eid: u32, offset: usize, len: usize) -> Option<Read> {
    let end = offset
        .checked_add(len)
        .filter(|&end| end <= SIZE && len > 0)?;
    let first = offset / PAGE;
    let nr = end.div_ceil(PAGE) - first;
    let ticket = backing.disk.enter()?;
    let io = Io::new(&backing.disk, ticket, eid, first, nr, None, ReadOwner).ok()?;
    io.prepare(Op::Read).ok()?.wait().ok()?;
    io.decrypt().ok()?;
    let buffer = if nr == PAGES {
        noio(|| KVec::from_elem(0u8, PAGE, GFP_KERNEL)).ok()?
    } else {
        KVec::new()
    };
    Some(Read { io, buffer })
}

/// Copies the bytes at `offset` of the extent into `dst`; false if the read does not cover
/// them, which the engine's reads rule out: the fault then fails as an I/O error.
pub(crate) fn copy(read: &Read, offset: usize, dst: &mut [u8]) -> bool {
    let at = offset.wrapping_sub(read.io.first() * PAGE);
    read.io.read_at(at, dst).is_ok()
}

/// Copies `len` bytes at `offset` of the extent into a pool object; false if the read covers
/// no such bytes. Does not sleep.
pub(crate) fn restore(read: &mut Read, offset: usize, len: usize, put: impl FnOnce(&[u8])) -> bool {
    let Some(buffer) = read.buffer.get_mut(..len) else {
        return false;
    };
    let at = offset.wrapping_sub(read.io.first() * PAGE);
    if read.io.read_at(at, buffer).is_err() {
        return false;
    }
    put(buffer);
    true
}

/// Holds the bios of a batch of writes back until it ends.
pub(crate) fn plug<R>(f: impl FnOnce() -> R) -> R {
    with_plug(f)
}

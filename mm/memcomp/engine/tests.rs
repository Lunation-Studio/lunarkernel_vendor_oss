// SPDX-License-Identifier: GPL-2.0-only

//! Host tests of the engine over a fake kernel side.
//!
//! The fake keeps objects, backing data and cgroups in maps, so a double free, a use after free
//! or a leak shows up as a missing or left-over key. Compression is run-length encoding: pages
//! of long runs compress well and noise grows past the huge class.

use std::cell::{
    Cell,
    RefCell, //
};
use std::collections::HashMap;
use std::sync::atomic::{
    AtomicBool,
    AtomicU32,
    AtomicU64,
    AtomicU8,
    AtomicUsize,
    Ordering::SeqCst, //
};
use std::sync::{
    Arc,
    Mutex,
    OnceLock, //
};

use super::extent::{
    self,
    Backing,
    OBJECTS,
    SIZE, //
};
use super::meta::{
    Entry,
    State, //
};
use super::owner::{
    Owner,
    OwnerStat,
    ROOT, //
};
use super::slot::Slot;
use super::table::Leaves;
use super::{
    Compressed,
    Engine,
    Env,
    Error,
    Sent,
    Source, //
};

mod interleave;
pub(crate) mod model;
mod wb;

pub(crate) const PAGE: usize = 4096;
const HUGE: usize = 3072;
pub(crate) const SLOTS_PER_LEAF: usize = 16;
const OWNERS_PER_LEAF: usize = 64;
const ALGO: u8 = 1;
/// A second compressor of the fake; any other number has no streams.
const OTHER: u8 = 2;
/// Extents of the fake backing device.
pub(crate) const EXTENTS: usize = 16;
/// What a fresh write's pages and a freed extent hold, so a missing tail zeroing or a read of
/// a freed extent shows.
const STALE: u8 = 0xa5;

pub(crate) type Test = Engine<Fake>;

thread_local! {
    static PREEMPT: Cell<i32> = const { Cell::new(0) };
}

/// Leaves in boxes: one spare for the whole fake, counted allocations.
pub(crate) struct FakeLeaves<T, const N: usize> {
    tops: Vec<OnceLock<Box<[T]>>>,
    spare: Mutex<Option<Box<[T]>>>,
    make: fn() -> T,
    pub(crate) allocs: AtomicUsize,
    pub(crate) frees: AtomicUsize,
    pub(crate) refills: AtomicUsize,
    pub(crate) fail: AtomicBool,
}

impl<T, const N: usize> FakeLeaves<T, N> {
    pub(crate) fn new(tops: usize, make: fn() -> T) -> FakeLeaves<T, N> {
        FakeLeaves {
            tops: (0..tops).map(|_| OnceLock::new()).collect(),
            spare: Mutex::new(None),
            make,
            allocs: AtomicUsize::new(0),
            frees: AtomicUsize::new(0),
            refills: AtomicUsize::new(0),
            fail: AtomicBool::new(false),
        }
    }

    pub(crate) fn leaf(&self) -> Box<[T]> {
        (0..N).map(|_| (self.make)()).collect()
    }

    pub(crate) fn give_spare(&self) {
        *self.spare.lock().unwrap() = Some(self.leaf());
    }

    pub(crate) fn has_spare(&self) -> bool {
        self.spare.lock().unwrap().is_some()
    }

    pub(crate) fn published(&self) -> usize {
        self.tops.iter().filter(|t| t.get().is_some()).count()
    }
}

impl<T, const N: usize> Leaves for FakeLeaves<T, N> {
    type Item = T;
    type Leaf = Box<[T]>;

    const LEN: usize = N;

    fn tops(&self) -> usize {
        self.tops.len()
    }

    fn get(&self, top: usize) -> Option<&[T]> {
        // The kernel's top array is not bounds-checked: the caller must stay inside it.
        assert!(top < self.tops.len(), "leaf lookup past the top array");
        model::point();
        self.tops.get(top)?.get().map(|leaf| &leaf[..])
    }

    fn publish(&self, top: usize, leaf: Box<[T]>) -> Result<&[T], Box<[T]>> {
        model::point();
        let cell = &self.tops[top];
        cell.set(leaf)?;
        Ok(&cell.get().unwrap()[..])
    }

    fn take_spare(&self) -> Option<Box<[T]>> {
        model::point();
        self.spare.lock().unwrap().take()
    }

    fn put_spare(&self, leaf: Box<[T]>) -> Option<Box<[T]>> {
        model::point();
        let mut spare = self.spare.lock().unwrap();
        if spare.is_some() {
            return Some(leaf);
        }
        *spare = Some(leaf);
        None
    }

    fn refill(&self) {
        self.refills.fetch_add(1, SeqCst);
    }

    fn alloc(&self) -> Option<Box<[T]>> {
        if self.fail.load(SeqCst) {
            return None;
        }
        self.allocs.fetch_add(1, SeqCst);
        Some(self.leaf())
    }

    fn free(&self, _: Box<[T]>) {
        self.frees.fetch_add(1, SeqCst);
    }
}

/// A fake memory cgroup.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cg {
    parent: Option<u32>,
    online: bool,
    owner: Option<u16>,
}

/// A compression stream of the fake: its compressor and its buffer.
pub(crate) struct FakeStream {
    algo: u8,
    buffer: RefCell<Vec<u8>>,
}

/// The fake backing device: extents in memory, their words and how often each went back.
pub(crate) struct FakeDisk {
    words: Vec<super::atomic::AtomicU64>,
    used: Mutex<Vec<bool>>,
    pub(crate) data: Mutex<Vec<Vec<u8>>>,
    pub(crate) released: Mutex<Vec<usize>>,
}

impl FakeDisk {
    pub(crate) fn new(extents: usize) -> FakeDisk {
        FakeDisk {
            words: (0..extents)
                .map(|_| super::atomic::AtomicU64::new(0))
                .collect(),
            used: Mutex::new(vec![false; extents]),
            data: Mutex::new(vec![vec![STALE; SIZE]; extents]),
            released: Mutex::new(vec![0; extents]),
        }
    }

    pub(crate) fn taken(&self, eid: u32) -> bool {
        self.used.lock().unwrap()[eid as usize]
    }

    /// Extents in use.
    pub(crate) fn in_use(&self) -> usize {
        self.used.lock().unwrap().iter().filter(|&&u| u).count()
    }

    /// Live objects, references and owner of extent `eid`.
    pub(crate) fn word(&self, eid: u32) -> (u64, u64, u16) {
        extent::fields(self.words[eid as usize].load(SeqCst))
    }
}

impl Backing for FakeDisk {
    fn words(&self) -> &[super::atomic::AtomicU64] {
        &self.words
    }

    fn alloc(&self) -> Option<u32> {
        model::point();
        let mut used = self.used.lock().unwrap();
        let eid = used.iter().position(|&u| !u)?;
        used[eid] = true;
        Some(eid as u32)
    }

    fn release(&self, eid: u32) {
        model::point();
        assert_eq!(
            self.words[eid as usize].load(SeqCst),
            0,
            "extent {eid} released with a word"
        );
        let mut used = self.used.lock().unwrap();
        assert!(used[eid as usize], "extent {eid} released twice");
        used[eid as usize] = false;
        self.released.lock().unwrap()[eid as usize] += 1;
        self.data.lock().unwrap()[eid as usize].fill(STALE);
    }
}

/// A write of the fake: the extent's bytes and the slots it took.
pub(crate) struct FakeWrite {
    eid: u32,
    owner: u16,
    data: Mutex<Vec<u8>>,
    taken: Mutex<Vec<u64>>,
}

/// The fake kernel side.
pub(crate) struct Fake {
    pub(crate) objects: Mutex<HashMap<u64, Vec<u8>>>,
    next_handle: AtomicU64,
    /// Freed handles, handed out again last freed first, as zsmalloc's slabs tend to.
    freed: Mutex<Vec<u64>>,
    /// Fast (non-sleeping) object allocations still to fail.
    pub(crate) fail_fast: AtomicUsize,
    /// Sleeping object allocations still to fail.
    pub(crate) fail_slow: AtomicUsize,
    /// Compressions still to fail.
    pub(crate) fail_compress: AtomicUsize,
    /// Compressions to run before the output grows by 16 bytes.
    pub(crate) longer_after: AtomicUsize,
    /// Object allocations left before every allocation fails.
    pub(crate) budget: AtomicUsize,
    /// Compressions run.
    pub(crate) compressions: AtomicUsize,
    pub(crate) cgs: Mutex<HashMap<u32, Cg>>,
    pub(crate) now: AtomicU32,
    pub(crate) swapoff: AtomicBool,
    /// The backing device, if one is attached.
    pub(crate) disk: Option<FakeDisk>,
    /// Asynchronous writes sent and not ended yet, oldest first.
    pub(crate) queued: Mutex<Vec<FakeWrite>>,
    /// Wakes of a teardown waiting for the gate.
    pub(crate) drained: Arc<AtomicUsize>,
    /// The backing state is freed: no read may run.
    pub(crate) torn_down: AtomicBool,
    /// Reads of the backing device fail.
    pub(crate) disk_fail: AtomicBool,
    /// Writes to the backing device fail.
    pub(crate) write_fail: AtomicBool,
    /// Writes cannot be started (no memory).
    pub(crate) no_write: AtomicBool,
    /// Copies into extent writes that succeed before every later one fails, as one past the
    /// end of its extent would.
    pub(crate) fill_ok: AtomicUsize,
    /// Copies out of an extent read fail, as one that the read does not cover would.
    pub(crate) copy_fail: AtomicBool,
    /// Slots one write takes at most.
    pub(crate) per_write: AtomicUsize,
    /// The decompressor accepts input that ends early, leaving the rest of the page.
    pub(crate) short_ok: AtomicBool,
    /// Extents sent.
    pub(crate) sent: AtomicUsize,
    /// Extents read.
    pub(crate) reads: AtomicUsize,
    /// Calls of `resched`, one after each leaf of a scan.
    pub(crate) rescheds: AtomicUsize,
    /// The compressor of new stores.
    pub(crate) algo: AtomicU8,
    /// The compressors of the streams taken, in order.
    pub(crate) streams_taken: Mutex<Vec<u8>>,
    /// The compressors of the streams objects were decompressed with, in order.
    pub(crate) decoded_with: Mutex<Vec<u8>>,
}

impl Fake {
    fn new() -> Fake {
        let root = Cg {
            parent: None,
            online: true,
            owner: None,
        };
        Fake {
            objects: Mutex::new(HashMap::new()),
            next_handle: AtomicU64::new(1),
            freed: Mutex::new(Vec::new()),
            fail_fast: AtomicUsize::new(0),
            fail_slow: AtomicUsize::new(0),
            fail_compress: AtomicUsize::new(0),
            longer_after: AtomicUsize::new(usize::MAX),
            budget: AtomicUsize::new(usize::MAX),
            compressions: AtomicUsize::new(0),
            cgs: Mutex::new(HashMap::from([(0, root)])),
            now: AtomicU32::new(0),
            swapoff: AtomicBool::new(false),
            disk: Some(FakeDisk::new(EXTENTS)),
            queued: Mutex::new(Vec::new()),
            drained: Arc::new(AtomicUsize::new(0)),
            torn_down: AtomicBool::new(false),
            disk_fail: AtomicBool::new(false),
            write_fail: AtomicBool::new(false),
            no_write: AtomicBool::new(false),
            fill_ok: AtomicUsize::new(usize::MAX),
            copy_fail: AtomicBool::new(false),
            per_write: AtomicUsize::new(OBJECTS),
            short_ok: AtomicBool::new(false),
            sent: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            rescheds: AtomicUsize::new(0),
            algo: AtomicU8::new(ALGO),
            streams_taken: Mutex::new(Vec::new()),
            decoded_with: Mutex::new(Vec::new()),
        }
    }

    /// Adds cgroup `id` under `parent`, online.
    pub(crate) fn cgroup(&self, id: u32, parent: u32) {
        let cg = Cg {
            parent: Some(parent),
            online: true,
            owner: None,
        };
        self.cgs.lock().unwrap().insert(id, cg);
    }

    /// Marks cgroup `id` dying, as the cgroup core does before its offline callbacks.
    pub(crate) fn kill(&self, id: u32) {
        model::point();
        self.cgs.lock().unwrap().get_mut(&id).unwrap().online = false;
    }

    pub(crate) fn owner_of(&self, id: u32) -> Option<u16> {
        self.cgs.lock().unwrap()[&id].owner
    }

    /// Puts the bytes of a write on the fake device.
    fn land(&self, write: &FakeWrite) {
        let disk = self.disk.as_ref().unwrap();
        disk.data.lock().unwrap()[write.eid as usize].copy_from_slice(&write.data.lock().unwrap());
    }

    pub(crate) fn live_objects(&self) -> usize {
        self.objects.lock().unwrap().len()
    }

    fn take_one(counter: &AtomicUsize) -> bool {
        counter
            .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
            .is_ok()
    }
}

impl Env for Fake {
    type Page = Mutex<Vec<u8>>;
    type Memcg = u32;
    type Disk = FakeDisk;
    type Write = FakeWrite;
    type Read = Vec<u8>;
    type Waker = Arc<AtomicUsize>;
    type Stream = FakeStream;
    type Slots = FakeLeaves<Slot, SLOTS_PER_LEAF>;
    type Owners = FakeLeaves<Owner, OWNERS_PER_LEAF>;

    const PAGE: usize = PAGE;

    fn read_page<R>(&self, page: &Self::Page, f: impl FnOnce(&[u8]) -> R) -> R {
        f(&page.lock().unwrap())
    }

    fn write_page<R>(&self, page: &Self::Page, f: impl FnOnce(&mut [u8]) -> R) -> R {
        f(&mut page.lock().unwrap())
    }

    fn compress<R>(&self, src: &[u8], f: impl FnOnce(Option<Compressed<'_>>) -> R) -> R {
        self.compressions.fetch_add(1, SeqCst);
        if Fake::take_one(&self.fail_compress) {
            return f(None);
        }
        let mut data = rle(src);
        if !Fake::take_one(&self.longer_after) {
            data.extend([0; 16]);
        }
        f(Some(Compressed {
            data: &data,
            algo: self.algo.load(SeqCst),
        }))
    }

    fn algo(&self) -> u8 {
        self.algo.load(SeqCst)
    }

    fn stream<R>(&self, algo: u8, f: impl FnOnce(Option<&FakeStream>) -> R) -> R {
        // Taking a stream may sleep: no slot lock may be held.
        assert_eq!(
            PREEMPT.with(Cell::get),
            0,
            "stream taken with preemption off"
        );
        self.streams_taken.lock().unwrap().push(algo);
        let stream = FakeStream {
            algo,
            buffer: RefCell::new(Vec::new()),
        };
        f([ALGO, OTHER].contains(&algo).then_some(&stream))
    }

    fn fetch(&self, stream: &FakeStream, handle: u64, len: usize) {
        let objects = self.objects.lock().unwrap();
        let object = objects.get(&handle).expect("fetch of a freed object");
        *stream.buffer.borrow_mut() = object[..len].to_vec();
    }

    fn decompress(&self, stream: &FakeStream, len: usize, page: &Self::Page) -> bool {
        // Decompressing may sleep: no slot lock may be held.
        assert_eq!(PREEMPT.with(Cell::get), 0, "decompress with preemption off");
        model::point();
        self.decoded_with.lock().unwrap().push(stream.algo);
        let buffer = stream.buffer.borrow();
        let short_ok = self.short_ok.load(SeqCst);
        self.write_page(page, |dst| unrle_to(&buffer[..len], dst, short_ok))
    }

    fn streams(&self) -> usize {
        4
    }

    fn huge_class(&self) -> usize {
        HUGE
    }

    fn alloc(&self, len: usize, wait: bool) -> Option<u64> {
        assert!(len <= PAGE && len > 0);
        if Fake::take_one(if wait {
            &self.fail_slow
        } else {
            &self.fail_fast
        }) {
            return None;
        }
        if !Fake::take_one(&self.budget) {
            return None;
        }
        let reused = self.freed.lock().unwrap().pop();
        let handle = reused.unwrap_or_else(|| self.next_handle.fetch_add(1, SeqCst));
        self.objects.lock().unwrap().insert(handle, vec![0; len]);
        Some(handle)
    }

    fn write_object(&self, handle: u64, data: &[u8]) {
        let mut objects = self.objects.lock().unwrap();
        let object = objects.get_mut(&handle).expect("write to a freed object");
        assert!(data.len() <= object.len(), "object too small");
        *object = data.to_vec();
    }

    fn read_object<R>(
        &self,
        _stream: &FakeStream,
        handle: u64,
        len: usize,
        f: impl FnOnce(&[u8]) -> R,
    ) -> R {
        let data = self
            .objects
            .lock()
            .unwrap()
            .get(&handle)
            .expect("read of a freed object")[..len]
            .to_vec();
        f(&data)
    }

    fn drop_object(&self, handle: u64) {
        let gone = self.objects.lock().unwrap().remove(&handle);
        assert!(gone.is_some(), "double free of object {handle}");
        self.freed.lock().unwrap().push(handle);
    }

    fn disk(&self) -> Option<&FakeDisk> {
        self.disk.as_ref()
    }

    fn write(&self, disk: &FakeDisk, eid: u32, owner: u16) -> Option<FakeWrite> {
        assert_eq!(
            PREEMPT.with(Cell::get),
            0,
            "write started with preemption off"
        );
        model::point();
        assert!(disk.taken(eid), "write of a free extent {eid}");
        if self.no_write.load(SeqCst) {
            return None;
        }
        Some(FakeWrite {
            eid,
            owner,
            data: Mutex::new(vec![STALE; SIZE]),
            taken: Mutex::new(Vec::new()),
        })
    }

    fn extent_of(&self, write: &FakeWrite) -> (u32, u16) {
        (write.eid, write.owner)
    }

    fn take(&self, write: &FakeWrite, entry: u64) -> bool {
        let mut taken = write.taken.lock().unwrap();
        if taken.len() >= self.per_write.load(SeqCst) {
            return false;
        }
        taken.push(entry);
        true
    }

    fn each_taken(&self, write: &FakeWrite, mut f: impl FnMut(u64)) {
        let taken = write.taken.lock().unwrap().clone();
        for entry in taken {
            f(entry);
        }
    }

    fn fill(&self, write: &FakeWrite, offset: usize, data: &[u8]) -> bool {
        if !Fake::take_one(&self.fill_ok) {
            return false;
        }
        write.data.lock().unwrap()[offset..offset + data.len()].copy_from_slice(data);
        true
    }

    fn submit(&self, write: FakeWrite, len: usize, sync: bool) -> Sent<FakeWrite> {
        // Sending may sleep: no slot lock may be held.
        assert_eq!(PREEMPT.with(Cell::get), 0, "write sent with preemption off");
        model::point();
        write.data.lock().unwrap()[len..].fill(0);
        self.sent.fetch_add(1, SeqCst);
        if !sync {
            self.queued.lock().unwrap().push(write);
            return Sent::Queued;
        }
        let ok = !self.write_fail.load(SeqCst);
        if ok {
            self.land(&write);
        }
        Sent::Done(write, ok)
    }

    fn read(&self, disk: &FakeDisk, eid: u32, offset: usize, len: usize) -> Option<Vec<u8>> {
        // The read sleeps: anything may run meanwhile.
        assert_eq!(PREEMPT.with(Cell::get), 0, "read with preemption off");
        model::point();
        assert!(
            !self.torn_down.load(SeqCst),
            "read after the backing state was freed"
        );
        assert!(disk.taken(eid), "read of a free extent {eid}");
        assert!(offset + len <= SIZE && len > 0);
        self.reads.fetch_add(1, SeqCst);
        if self.disk_fail.load(SeqCst) {
            return None;
        }
        Some(disk.data.lock().unwrap()[eid as usize].clone())
    }

    fn copy(&self, read: &mut Vec<u8>, offset: usize, dst: &mut [u8]) -> bool {
        if self.copy_fail.load(SeqCst) {
            return false;
        }
        dst.copy_from_slice(&read[offset..offset + dst.len()]);
        true
    }

    fn load(&self, stream: &FakeStream, read: &mut Vec<u8>, offset: usize, len: usize) -> bool {
        if self.copy_fail.load(SeqCst) {
            return false;
        }
        *stream.buffer.borrow_mut() = read[offset..offset + len].to_vec();
        true
    }

    fn restore(&self, read: &mut Vec<u8>, offset: usize, len: usize, handle: u64) -> bool {
        self.write_object(handle, &read[offset..offset + len]);
        true
    }

    fn plug<R>(&self, f: impl FnOnce() -> R) -> R {
        f()
    }

    fn packed(&self) {
        model::point();
    }

    fn waker(&self) -> Arc<AtomicUsize> {
        self.drained.clone()
    }

    fn wake(waker: Arc<AtomicUsize>) {
        waker.fetch_add(1, SeqCst);
    }

    fn owner(&self, memcg: &u32) -> Option<u16> {
        model::point();
        self.cgs.lock().unwrap()[memcg].owner
    }

    fn attach(&self, memcg: &u32, id: u16) -> Result<(), u16> {
        model::point();
        let mut cgs = self.cgs.lock().unwrap();
        let cg = cgs.get_mut(memcg).unwrap();
        match cg.owner {
            Some(other) => Err(other),
            None => {
                cg.owner = Some(id);
                Ok(())
            }
        }
    }

    fn detach(&self, memcg: &u32, id: u16) -> bool {
        model::point();
        let mut cgs = self.cgs.lock().unwrap();
        let cg = cgs.get_mut(memcg).unwrap();
        if cg.owner == Some(id) {
            cg.owner = None;
            true
        } else {
            false
        }
    }

    fn parent(&self, memcg: &u32) -> Option<u32> {
        self.cgs.lock().unwrap()[memcg].parent
    }

    fn online(&self, memcg: &u32) -> bool {
        model::point();
        self.cgs.lock().unwrap()[memcg].online
    }

    fn now(&self) -> u16 {
        self.now.load(SeqCst) as u16
    }

    fn swapoff(&self) -> bool {
        self.swapoff.load(SeqCst)
    }

    fn preempt_off(&self) {
        PREEMPT.with(|p| p.set(p.get() + 1));
    }

    fn preempt_on(&self) {
        PREEMPT.with(|p| {
            assert!(p.get() > 0, "preemption enabled more often than disabled");
            p.set(p.get() - 1);
        });
    }

    fn relax(&self) {
        model::spin();
    }

    fn resched(&self) {
        assert_eq!(PREEMPT.with(Cell::get), 0, "resched with preemption off");
        self.rescheds.fetch_add(1, SeqCst);
    }
}

/// Run-length encoding: (run, byte) pairs, runs of 1 to 255.
fn rle(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let byte = src[i];
        let mut run = 1;
        while i + run < src.len() && src[i + run] == byte && run < 255 {
            run += 1;
        }
        out.extend([run as u8, byte]);
        i += run;
    }
    out
}

fn unrle(src: &[u8], dst: &mut [u8]) -> bool {
    unrle_to(src, dst, false)
}

/// [`unrle`], accepting input that ends before the page with `short_ok`.
fn unrle_to(src: &[u8], dst: &mut [u8], short_ok: bool) -> bool {
    let mut at = 0;
    for pair in src.chunks(2) {
        let [run, byte] = pair else {
            return false;
        };
        let end = at + *run as usize;
        if *run == 0 || end > dst.len() {
            return false;
        }
        dst[at..end].fill(*byte);
        at = end;
    }
    short_ok || at == dst.len()
}

/// An engine over `tops` leaves of slots, with a backing device of [`EXTENTS`] extents.
pub(crate) fn engine(tops: usize) -> Test {
    engine_with(tops, Some(FakeDisk::new(EXTENTS)))
}

/// An engine over `tops` leaves of slots and `disk`.
pub(crate) fn engine_with(tops: usize, disk: Option<FakeDisk>) -> Test {
    let owners = (1 << 16) / OWNERS_PER_LEAF;
    let mut fake = Fake::new();
    fake.disk = disk;
    Engine::new(
        fake,
        FakeLeaves::new(tops, Slot::new),
        FakeLeaves::new(owners, Owner::new),
    )
    .unwrap()
}

/// A page of 64 runs, compressing to 128 bytes; `seed` picks the bytes.
pub(crate) fn runs(seed: u8) -> Mutex<Vec<u8>> {
    Mutex::new(
        (0..PAGE)
            .map(|i| seed.wrapping_add((i / 64) as u8))
            .collect(),
    )
}

/// A page of noise, stored raw.
pub(crate) fn noise(seed: u64) -> Mutex<Vec<u8>> {
    let mut x = seed | 1;
    let bytes = (0..PAGE)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    Mutex::new(bytes)
}

pub(crate) fn blank() -> Mutex<Vec<u8>> {
    Mutex::new(vec![0xee; PAGE])
}

pub(crate) fn bytes(page: &Mutex<Vec<u8>>) -> Vec<u8> {
    page.lock().unwrap().clone()
}

/// What the slots hold, against the counters, the owners and the fake's objects.
pub(crate) fn check(e: &Test) {
    let mut pages = 0;
    let mut compressed = 0;
    let mut same = 0;
    let mut raw = 0;
    let mut pool = 0;
    let mut disk = 0;
    let mut owners: HashMap<u16, (u64, u64, u64, u64)> = HashMap::new();
    // Slots that queued writes took, and the writer references they hold by extent.
    let mut held = Vec::new();
    let mut writers: HashMap<u32, u64> = HashMap::new();
    for write in e.env.queued.lock().unwrap().iter() {
        *writers.entry(write.eid).or_default() += 1;
        for &taken in write.taken.lock().unwrap().iter() {
            held.push(extent::untake(taken).0);
        }
    }
    // Live objects and their owner by extent.
    let mut live: HashMap<u32, (u64, u16)> = HashMap::new();
    let mut index = 0;
    e.slots.each_leaf(|first, leaf| {
        for (i, slot) in leaf.iter().enumerate() {
            index = first + i;
            let meta = slot.peek();
            assert!(
                !meta.locked() && !meta.freeing(),
                "slot left locked or marked"
            );
            let entry = slot.entry();
            if meta.busy() || entry.state == State::Moving {
                assert!(held.contains(&index), "slot {index} busy without a write");
            }
            if entry.state == State::Disk {
                let eid = extent::eid(entry.handle);
                let count = live.entry(eid).or_insert((0, entry.owner));
                count.0 += 1;
                assert_eq!(count.1, entry.owner, "extent {eid} holds two owners");
            }
            if entry.state == State::Empty {
                continue;
            }
            pages += 1;
            compressed += entry.len as u64;
            let counts = owners.entry(entry.owner).or_default();
            match entry.state {
                State::Same => same += 1,
                State::Pool | State::Moving => {
                    pool += 1;
                    raw += u64::from(entry.len == PAGE);
                }
                _ => disk += 1,
            }
            if entry.state == State::Disk {
                counts.2 += 1;
                counts.3 += entry.len as u64;
            } else {
                counts.0 += 1;
                counts.1 += entry.len as u64;
            }
        }
        true
    });
    let snap = e.snapshot();
    assert_eq!(snap.pages, pages, "pages");
    assert_eq!(snap.compressed, compressed, "compressed");
    assert_eq!(snap.samefill_pages, same, "samefill_pages");
    assert_eq!(snap.raw_pages, raw, "raw_pages");
    assert_eq!(snap.swapped_entries, disk, "swapped_entries");
    assert_eq!(e.env.live_objects(), pool, "objects");
    // Each extent: in use exactly when its word is not zero, with the live objects that the
    // slots say, the queued writers' references and nothing else, and the owner of its objects.
    let mut extents: HashMap<u16, u64> = HashMap::new();
    if let Some(fake) = &e.env.disk {
        for eid in 0..fake.words.len() as u32 {
            let (count, refs, owner) = fake.word(eid);
            let want = live.get(&eid).copied().unwrap_or((0, owner));
            assert_eq!((count, owner), want, "extent {eid} live objects and owner");
            assert_eq!(
                refs,
                writers.get(&eid).copied().unwrap_or(0),
                "extent {eid} references"
            );
            assert_eq!(fake.taken(eid), count + refs > 0, "extent {eid} in use");
            if count > 0 {
                *extents.entry(owner).or_default() += 1;
            }
        }
    } else {
        assert_eq!(disk, 0, "disk objects without a disk");
    }
    let in_flight = e.env.queued.lock().unwrap().len();
    assert_eq!(e.gate().idle(), in_flight == 0, "I/O left in the gate");
    let mut sum = OwnerStat::default();
    for id in 0..=u16::MAX {
        let Some(owner) = e.owners.get(id) else {
            continue;
        };
        let stat = owner.read();
        sum = add_stats(sum, stat);
        let want = owners.get(&id).copied().unwrap_or_default();
        let have = (stat.comp_pages, stat.comp_size, stat.wb_pages, stat.wb_size);
        assert_eq!(have, want, "owner {id} numbers");
        let want = extents.get(&id).copied().unwrap_or_default();
        assert_eq!(stat.wb_exts, want, "owner {id} extents");
        let (refs, phase, _, _) = e.owners.inspect(id);
        if phase == 0 {
            assert_eq!(refs, 0, "free owner {id} with references");
        }
    }
    assert_eq!(e.totals(), sum, "totals against the sum of every owner");
    assert_eq!(
        e.snapshot().wb_extents,
        extents.values().sum::<u64>(),
        "extents in use"
    );
    assert_eq!(PREEMPT.with(Cell::get), 0, "preemption left off");
}

/// The field-by-field sum of two owners' numbers.
pub(crate) fn add_stats(a: OwnerStat, b: OwnerStat) -> OwnerStat {
    OwnerStat {
        comp_pages: a.comp_pages + b.comp_pages,
        comp_size: a.comp_size + b.comp_size,
        comp_fault: a.comp_fault + b.comp_fault,
        comp_drop: a.comp_drop + b.comp_drop,
        wb_exts: a.wb_exts + b.wb_exts,
        wb_pages: a.wb_pages + b.wb_pages,
        wb_size: a.wb_size + b.wb_size,
        wb_fault: a.wb_fault + b.wb_fault,
        wb_drop: a.wb_drop + b.wb_drop,
    }
}

/// Asserts that the calling thread left preemption on.
pub(crate) fn balanced() {
    assert_eq!(PREEMPT.with(Cell::get), 0, "preemption left off");
}

/// Ids in use; 1 is the root alone.
pub(crate) fn used(e: &Test) -> u32 {
    e.owners.inspect(ROOT).3
}

/// Puts `entry` into slot `index` as a completed writeback would, with `data` at its position
/// on the fake device; for disk states.
pub(crate) fn plant(e: &Test, index: usize, entry: Entry, data: &[u8]) {
    assert_eq!(entry.state, State::Disk);
    let fake = e.env.disk.as_ref().unwrap();
    let (eid, offset) = (extent::eid(entry.handle), extent::offset(entry.handle));
    let new = {
        let mut used = fake.used.lock().unwrap();
        let new = !used[eid as usize];
        if new {
            used[eid as usize] = true;
            assert!(extent::start(&fake.words[eid as usize], entry.owner));
            fake.data.lock().unwrap()[eid as usize].fill(0);
        }
        new
    };
    fake.data.lock().unwrap()[eid as usize][offset..offset + data.len()].copy_from_slice(data);
    let slot = e.slots.grow(index).unwrap();
    e.owners.hold(entry.owner);
    let lock = e.lock(slot);
    assert_eq!(lock.replace(entry).state, State::Empty);
    let owner = e.owners.get(entry.owner).unwrap();
    let change = extent::live_up(&fake.words[eid as usize]);
    e.changed(fake, eid, change, Some(owner));
    if new {
        // The write that put it there has ended.
        assert!(!extent::put(&fake.words[eid as usize]).free);
    }
    super::stats::inc(&e.stats.pages);
    super::stats::add(&e.stats.compressed, entry.len as u64);
    super::stats::inc(&e.stats.swapped_entries);
    super::stats::add(&e.stats.wb_bytes, entry.len as u64);
    super::stats::inc(&owner.wb_pages);
    super::stats::add(&owner.wb_size, entry.len as u64);
    drop(lock);
}

/// Ends the oldest queued write, `ok` or failed; false if none is queued.
pub(crate) fn finish(e: &Test, ok: bool) -> bool {
    let write = {
        let mut queued = e.env.queued.lock().unwrap();
        if queued.is_empty() {
            return false;
        }
        queued.remove(0)
    };
    if ok {
        e.env.land(&write);
    }
    e.written(&write, ok);
    true
}

#[test]
fn stores_and_loads_a_compressible_page() {
    let e = engine(4);
    let page = runs(3);
    e.store(5, &page, None, Source::Kswapd).unwrap();
    let entry = e.slots.get(5).unwrap().entry();
    assert_eq!(entry.state, State::Pool);
    assert_eq!(entry.len, 128);
    assert_eq!(entry.algo, ALGO);
    let out = blank();
    e.load(5, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    let snap = e.snapshot();
    assert_eq!((snap.pages, snap.compressed, snap.bg_store_ok), (1, 128, 1));
    assert_eq!(e.owner_stat(None).comp_fault, 1);
    check(&e);
}

#[test]
fn a_load_takes_the_stream_of_the_compressor_that_stored_the_page() {
    let e = engine(4);
    let page = runs(3);
    e.store(5, &page, None, Source::Kswapd).unwrap();
    e.env.algo.store(OTHER, SeqCst);
    let out = blank();
    e.load(5, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    assert_eq!(*e.env.streams_taken.lock().unwrap(), [OTHER, ALGO]);
    assert_eq!(*e.env.decoded_with.lock().unwrap(), [ALGO]);
    check(&e);
}

#[test]
fn a_load_of_a_compressor_without_streams_fails() {
    let e = engine(4);
    let page = runs(3);
    e.env.algo.store(9, SeqCst);
    e.store(5, &page, None, Source::Kswapd).unwrap();
    e.env.algo.store(ALGO, SeqCst);
    assert_eq!(e.load(5, &blank()), Err(Error::Io));
    assert_eq!(*e.env.streams_taken.lock().unwrap(), [ALGO, 9]);
    assert!(e.env.decoded_with.lock().unwrap().is_empty());
    assert_eq!(e.snapshot().decompress_fail, 1);
    assert_eq!(e.slots.get(5).unwrap().entry().state, State::Pool);
    check(&e);
}

#[test]
fn keeps_same_filled_pages_as_their_word() {
    let e = engine(4);
    for (index, byte) in [(0, 0u8), (1, 0xab)] {
        let page = Mutex::new(vec![byte; PAGE]);
        e.store(index, &page, None, Source::Direct).unwrap();
        let entry = e.slots.get(index).unwrap().entry();
        assert_eq!(entry.state, State::Same);
        assert_eq!(entry.handle, u64::from_ne_bytes([byte; 8]));
        let out = blank();
        e.load(index, &out).unwrap();
        assert_eq!(bytes(&out), bytes(&page));
    }
    assert_eq!(e.env.live_objects(), 0);
    let snap = e.snapshot();
    assert_eq!(
        (snap.samefill_pages, snap.compressed, snap.direct_store_ok),
        (2, 0, 2)
    );
    check(&e);
}

#[test]
fn a_page_differing_only_in_its_last_word_is_not_same_filled() {
    let e = engine(1);
    let mut data = vec![7u8; PAGE];
    data[PAGE - 1] = 8;
    e.store(0, &Mutex::new(data), None, Source::Other).unwrap();
    assert_eq!(e.slots.get(0).unwrap().entry().state, State::Pool);
    check(&e);
}

#[test]
fn stores_incompressible_pages_raw() {
    let e = engine(1);
    let page = noise(9);
    e.store(0, &page, None, Source::Other).unwrap();
    let entry = e.slots.get(0).unwrap().entry();
    assert_eq!((entry.state, entry.len), (State::Pool, PAGE));
    let out = blank();
    e.load(0, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    let snap = e.snapshot();
    assert_eq!(
        (snap.raw_pages, snap.raw_store, snap.incompressible),
        (1, 1, 1)
    );
    assert_eq!(snap.compressed, PAGE as u64);
    e.free(0);
    assert_eq!(e.snapshot().raw_pages, 0);
    assert_eq!(e.snapshot().raw_store, 1);
    check(&e);
}

#[test]
fn retries_a_failed_fast_allocation_and_compresses_again() {
    let e = engine(1);
    e.env.fail_fast.store(1, SeqCst);
    let page = runs(1);
    e.store(0, &page, None, Source::Kswapd).unwrap();
    let snap = e.snapshot();
    assert_eq!(
        (
            snap.zs_fast_fail,
            snap.zs_retry,
            snap.zs_retry_success,
            snap.zs_fail
        ),
        (1, 1, 1, 0)
    );
    let out = blank();
    e.load(0, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    check(&e);
}

#[test]
fn retries_a_raw_page_without_compressing_again() {
    let e = engine(1);
    e.env.fail_fast.store(1, SeqCst);
    let page = noise(4);
    e.store(0, &page, None, Source::Kswapd).unwrap();
    assert_eq!(e.env.compressions.load(SeqCst), 1);
    let out = blank();
    e.load(0, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    check(&e);
}

#[test]
fn fails_a_store_when_no_object_can_be_had() {
    let e = engine(1);
    e.env.fail_fast.store(1, SeqCst);
    e.env.fail_slow.store(1, SeqCst);
    let err = e.store(0, &runs(1), None, Source::Kswapd);
    assert_eq!(err, Err(Error::NoMem));
    let snap = e.snapshot();
    assert_eq!(
        (snap.zs_retry_fail, snap.zs_fail, snap.bg_store_fail),
        (1, 1, 1)
    );
    assert_eq!(snap.pages, 0);
    check(&e);
}

#[test]
fn frees_the_object_when_the_second_compression_is_longer() {
    let e = engine(1);
    e.env.fail_fast.store(1, SeqCst);
    e.env.longer_after.store(1, SeqCst);
    let err = e.store(0, &runs(1), None, Source::Kswapd);
    assert_eq!(err, Err(Error::NoMem));
    assert_eq!(e.snapshot().zs_alloc_other_fail, 1);
    assert_eq!(e.env.live_objects(), 0);
    check(&e);
}

#[test]
fn counts_a_compressor_failure() {
    let e = engine(1);
    e.env.fail_compress.store(1, SeqCst);
    assert_eq!(
        e.store(0, &runs(1), None, Source::Other),
        Err(Error::Compress)
    );
    let snap = e.snapshot();
    assert_eq!((snap.compress_fail, snap.pageout_store_fail), (1, 1));
    check(&e);
}

#[test]
fn an_overwrite_frees_the_old_object() {
    let e = engine(1);
    e.store(0, &runs(1), None, Source::Other).unwrap();
    e.store(0, &noise(2), None, Source::Other).unwrap();
    assert_eq!(e.env.live_objects(), 1);
    assert_eq!(e.slots.get(0).unwrap().entry().len, PAGE);
    assert_eq!(e.owner_stat(None).comp_drop, 128);
    check(&e);
}

#[test]
fn free_takes_the_entry_out() {
    let e = engine(2);
    e.store(17, &runs(1), None, Source::Other).unwrap();
    e.free(17);
    assert_eq!(e.slots.get(17).unwrap().entry(), Entry::EMPTY);
    let snap = e.snapshot();
    assert_eq!(
        (snap.pages, snap.compressed, snap.free_delegated),
        (0, 0, 0)
    );
    // A slot without a leaf and an empty slot.
    e.free(3);
    e.free(18);
    let out = blank();
    e.load(17, &out).unwrap();
    assert_eq!(bytes(&out), vec![0; PAGE]);
    e.load(3, &out).unwrap();
    check(&e);
}

#[test]
fn a_free_while_locked_is_done_by_the_holder() {
    let e = engine(1);
    e.store(0, &runs(1), None, Source::Other).unwrap();
    let slot = e.slots.get(0).unwrap();
    let lock = e.lock(slot);
    e.free(0);
    assert_eq!(e.snapshot().free_delegated, 1);
    assert_eq!(e.env.live_objects(), 1, "freed under the holder's feet");
    drop(lock);
    assert_eq!(e.env.live_objects(), 0);
    check(&e);
}

#[test]
fn discard_frees_a_range_and_stops_at_the_end() {
    let e = engine(2);
    for index in 10..20 {
        e.store(index, &runs(index as u8), None, Source::Other)
            .unwrap();
    }
    e.discard(12, usize::MAX);
    assert_eq!(e.snapshot().pages, 2);
    check(&e);
}

#[test]
fn takes_the_spare_leaf_first_then_allocates() {
    let e = engine(4);
    e.slots.leaves().give_spare();
    e.store(0, &runs(1), None, Source::Other).unwrap();
    assert_eq!(e.slots.leaves().refills.load(SeqCst), 1);
    assert_eq!(e.slots.leaves().allocs.load(SeqCst), 0);
    e.store(SLOTS_PER_LEAF, &runs(1), None, Source::Other)
        .unwrap();
    assert_eq!(e.slots.leaves().allocs.load(SeqCst), 1);
    // The spare was empty: it is asked for again.
    assert_eq!(e.slots.leaves().refills.load(SeqCst), 2);
    e.slots.leaves().fail.store(true, SeqCst);
    let err = e.store(2 * SLOTS_PER_LEAF, &runs(1), None, Source::Other);
    assert_eq!(err, Err(Error::NoMem));
    assert_eq!(e.snapshot().leaf_fail, 1);
    // A slot of an existing leaf needs no allocation.
    e.store(1, &runs(1), None, Source::Other).unwrap();
    assert_eq!(
        e.store(4 * SLOTS_PER_LEAF, &runs(1), None, Source::Other),
        Err(Error::Range)
    );
    check(&e);
}

#[test]
fn a_failed_folio_takes_its_stored_pages_out() {
    let e = engine(1);
    let pages = [runs(1), runs(2), runs(3)];
    e.store_folio(4, pages.iter(), None, Source::Kswapd)
        .unwrap();
    assert_eq!(e.snapshot().bg_store_ok, 3);
    // Two objects, then none: the third page fails both attempts.
    e.env.budget.store(2, SeqCst);
    let err = e.store_folio(8, pages.iter(), None, Source::Kswapd);
    assert_eq!(err, Err(Error::NoMem));
    let snap = e.snapshot();
    assert_eq!((snap.pages, snap.bg_store_fail), (3, 3));
    for index in 8..11 {
        assert_eq!(e.slots.get(index).unwrap().entry(), Entry::EMPTY);
    }
    check(&e);
}

#[test]
fn counts_owners_up_the_cgroup_tree_and_folds_orphans() {
    let e = engine(1);
    e.env.cgroup(1, 0);
    e.env.cgroup(2, 1);
    e.store(0, &runs(1), Some(&2), Source::Other).unwrap();
    e.store(1, &runs(2), Some(&1), Source::Other).unwrap();
    let (a, b) = (e.env.owner_of(1).unwrap(), e.env.owner_of(2).unwrap());
    assert_ne!(a, b);
    assert_eq!(e.owners.inspect(b).2, a, "parent of the child's owner");
    assert_eq!(e.owner_stat(Some(&2)).comp_pages, 1);
    assert_eq!(e.owner_stat(Some(&1)).comp_pages, 1);
    // The child goes offline: its object is reported with the parent.
    e.env.kill(2);
    e.offline(&2);
    assert_eq!(e.owner_stat(Some(&1)).comp_pages, 2);
    assert_eq!(e.owners.inspect(b).1, 2, "orphan");
    // A store for the dying child is counted for the parent.
    e.store(2, &runs(3), Some(&2), Source::Other).unwrap();
    assert_eq!(e.slots.get(2).unwrap().entry().owner, a);
    // Its last object goes: the orphan is freed and its drops stay with the parent.
    e.free(0);
    assert_eq!(e.owners.inspect(b).1, 0, "freed");
    let stat = e.owner_stat(Some(&1));
    assert_eq!((stat.comp_pages, stat.comp_drop), (2, 128));
    assert_eq!(used(&e), 2);
    check(&e);
}

#[test]
fn totals_are_the_sum_of_the_online_owners_with_their_orphans() {
    let e = engine(2);
    e.env.cgroup(1, 0);
    e.env.cgroup(2, 1);
    e.env.cgroup(3, 2);
    e.env.cgroup(4, 0);
    let out = blank();
    // Compressed, same-filled and raw pages of four cgroups and the root.
    e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
    e.store(1, &runs(2), Some(&2), Source::Other).unwrap();
    e.store(2, &Mutex::new(vec![7; PAGE]), Some(&3), Source::Other)
        .unwrap();
    e.store(3, &noise(4), Some(&3), Source::Kswapd).unwrap();
    e.store(4, &runs(5), Some(&4), Source::Direct).unwrap();
    e.store(5, &runs(6), None, Source::Kswapd).unwrap();
    for index in [0, 2, 3, 3, 5] {
        e.load(index, &out).unwrap();
    }
    // An object on the backing device, read once.
    let page = runs(9);
    let data = rle(&bytes(&page));
    let entry = Entry {
        state: State::Disk,
        handle: 5,
        len: data.len(),
        algo: ALGO,
        owner: e.env.owner_of(2).unwrap(),
        age: 0,
    };
    plant(&e, 6, entry, &data);
    e.load(6, &out).unwrap();
    // Frees, an overwrite, and two levels going offline under a cgroup that stays.
    e.free(4);
    e.store(1, &runs(3), Some(&2), Source::Other).unwrap();
    for cgroup in [3, 2] {
        e.env.kill(cgroup);
        e.offline(&cgroup);
    }
    e.free(2);
    let mut online = OwnerStat::default();
    for memcg in [1, 4] {
        online = add_stats(online, e.owner_stat(Some(&memcg)));
    }
    online = add_stats(online, e.owner_stat(None));
    let totals = e.totals();
    assert_eq!(online, totals, "online owners with their orphans");
    assert_eq!((totals.comp_fault, totals.wb_fault), (5, 1));
    assert_eq!((totals.wb_pages, totals.wb_size), (1, data.len() as u64));
    let snap = e.snapshot();
    assert_eq!(totals.comp_pages + totals.wb_pages, snap.pages);
    // The orphans of 2 and 3 are reported with 1, the nearest online ancestor.
    let parent = e.owner_stat(Some(&1));
    assert_eq!((parent.comp_pages, parent.wb_pages), (3, 1));
    assert_eq!(
        e.owner_stat(Some(&3)),
        OwnerStat::default(),
        "offline cgroup"
    );
    // Everything freed: the cumulative drops stay, the rest is zero.
    for index in 0..7 {
        e.free(index);
    }
    let totals = e.totals();
    assert_eq!(
        (totals.comp_pages, totals.comp_size, totals.wb_pages),
        (0, 0, 0)
    );
    assert_eq!(totals.wb_drop, data.len() as u64);
    let online = [Some(&1), Some(&4), None]
        .into_iter()
        .fold(OwnerStat::default(), |sum, memcg| {
            add_stats(sum, e.owner_stat(memcg))
        });
    assert_eq!(online, totals);
    check(&e);
}

#[test]
fn an_owner_without_objects_lives_while_its_cgroup_is_online() {
    let e = engine(1);
    e.env.cgroup(1, 0);
    e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
    e.free(0);
    let id = e.env.owner_of(1).unwrap();
    assert_eq!(e.owners.inspect(id).0, 1, "the cgroup's reference only");
    e.env.kill(1);
    e.offline(&1);
    assert_eq!(e.owners.inspect(id).1, 0);
    assert_eq!(used(&e), 1);
    check(&e);
}

#[test]
fn reuses_freed_ids_and_falls_back_to_the_root_when_none_is_left() {
    let e = engine(1);
    let mut ids = Vec::new();
    while let Some(id) = e.owners.claim(ROOT) {
        e.owners.hold(ROOT);
        ids.push(id);
    }
    assert_eq!(ids.len(), (1 << 16) - 1);
    // Out of ids: a new cgroup is counted under the root.
    e.env.cgroup(1, 0);
    e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
    assert_eq!(e.slots.get(0).unwrap().entry().owner, ROOT);
    assert_eq!(e.snapshot().owner_exhausted, 1);
    // Free one: it is handed out again.
    let freed = ids[4000];
    e.owners.offline(freed);
    e.owners.put(freed);
    assert_eq!(e.owners.claim(ROOT), Some(freed));
    check(&e);
}

#[test]
fn reads_and_frees_objects_on_the_backing_device() {
    let e = engine(1);
    let page = runs(6);
    let data = rle(&bytes(&page));
    let entry = Entry {
        state: State::Disk,
        handle: 77,
        len: data.len(),
        algo: ALGO,
        owner: ROOT,
        age: 0,
    };
    plant(&e, 3, entry, &data);
    check(&e);
    let out = blank();
    e.env.swapoff.store(true, SeqCst);
    e.load(3, &out).unwrap();
    assert_eq!(bytes(&out), bytes(&page));
    let snap = e.snapshot();
    assert_eq!(
        (
            snap.swapped_read_io,
            snap.swapoff_read_io,
            snap.swapoff_entries
        ),
        (1, 1, 1)
    );
    assert_eq!(e.owner_stat(None).wb_fault, 1);
    assert_eq!(e.owner_stat(None).wb_exts, 1);
    e.env.disk_fail.store(true, SeqCst);
    assert_eq!(e.load(3, &out), Err(Error::Io));
    // A pin fails when the extent has as many readers as its word counts.
    e.env.disk_fail.store(false, SeqCst);
    let word = &e.env.disk.as_ref().unwrap().words[0];
    let mut pins = 0;
    while extent::get(word) {
        pins += 1;
    }
    assert_eq!(e.load(3, &out), Err(Error::Io));
    for _ in 0..pins {
        extent::put(word);
    }
    let snap = e.snapshot();
    assert_eq!((snap.swapped_read_error, snap.swapoff_fail), (2, 2));
    assert!(e.gate().idle());
    // After a stop, reads are turned away before they pin anything.
    assert!(e.gate().stop());
    assert_eq!(e.load(3, &out), Err(Error::Io));
    assert_eq!(e.snapshot().swapped_read_error, 3);
    assert_eq!(e.env.disk.as_ref().unwrap().word(0), (1, 0, ROOT));
    e.free(3);
    assert_eq!(e.env.disk.as_ref().unwrap().in_use(), 0);
    assert_eq!(e.env.disk.as_ref().unwrap().released.lock().unwrap()[0], 1);
    assert_eq!(e.owner_stat(None).wb_drop, data.len() as u64);
    assert_eq!(e.owner_stat(None).wb_exts, 0);
    e.env.swapoff.store(false, SeqCst);
    check(&e);
}

#[test]
fn picks_the_oldest_objects_of_one_owner() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    // Ages 0..8 in steps of two buckets; slot i stored at tick 2048 * i.
    for i in 0..8 {
        e.env.now.store(2048 * i as u32, SeqCst);
        e.store(i, &runs(i as u8), Some(&1), Source::Other).unwrap();
    }
    // Another owner's old object and a same-filled page are never picked.
    e.env.now.store(0, SeqCst);
    e.store(20, &runs(9), None, Source::Other).unwrap();
    e.store(21, &Mutex::new(vec![0; PAGE]), Some(&1), Source::Other)
        .unwrap();
    e.env.now.store(2048 * 8, SeqCst);
    let id = e.env.owner_of(1).unwrap();
    let mut got = Vec::new();
    let picked = e.pick(id, 3 * 128, |index| {
        got.push(index);
        true
    });
    assert_eq!(got, vec![0, 1, 2]);
    assert_eq!(picked, 3 * 128);
    // A full taker stops the pick.
    let mut got = Vec::new();
    e.pick(id, u64::MAX, |index| {
        got.push(index);
        got.len() < 2
    });
    assert_eq!(got, vec![0, 1]);
    // More than there is: everything.
    assert_eq!(e.pick(id, u64::MAX, |_| true), 8 * 128);
    assert_eq!(e.pick(id, 0, |_| true), 0);
    check(&e);
}

/// A page of `n` runs, compressing to about `2 * n` bytes.
fn runs_of(n: usize, seed: u8) -> Mutex<Vec<u8>> {
    let run = PAGE.div_ceil(n);
    Mutex::new(
        (0..PAGE)
            .map(|i| seed.wrapping_add((i / run) as u8))
            .collect(),
    )
}

#[test]
fn a_pick_takes_older_buckets_whole_and_of_the_cut_only_the_rest() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    // A young 128-byte object at a low slot, an older 92-byte one at a high slot.
    e.env.now.store(4096, SeqCst);
    e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
    e.env.now.store(0, SeqCst);
    e.store(9, &runs_of(46, 2), Some(&1), Source::Other)
        .unwrap();
    assert_eq!(e.slots.get(9).unwrap().entry().len, 92);
    e.env.now.store(8192, SeqCst);
    let id = e.env.owner_of(1).unwrap();
    let mut got = Vec::new();
    e.pick(id, 100, |index| {
        got.push(index);
        true
    });
    assert_eq!(got, vec![0, 9]);
    // Asking for no more than the older bucket holds leaves the young object alone.
    let mut got = Vec::new();
    e.pick(id, 92, |index| {
        got.push(index);
        true
    });
    assert_eq!(got, vec![9]);
}

#[test]
fn a_pick_bounds_what_stores_during_its_scan_add() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    e.store(0, &runs(0), Some(&1), Source::Other).unwrap();
    e.env.now.store(8192, SeqCst);
    let id = e.env.owner_of(1).unwrap();
    // Less than asked for at the first pass; the taker stores eight new objects behind it.
    let mut got = Vec::new();
    let picked = e.pick(id, 256, |index| {
        if index == 0 {
            for i in 1..9 {
                e.store(i, &runs(i as u8), Some(&1), Source::Other).unwrap();
            }
        }
        got.push(index);
        true
    });
    assert_eq!(got, vec![0, 1]);
    assert_eq!(picked, 256);
}

#[test]
fn a_pick_passes_over_slots_a_writeback_holds() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    for i in 0..3 {
        e.store(i, &runs(i as u8), Some(&1), Source::Other).unwrap();
    }
    let slot = e.slots.get(1).unwrap();
    let lock = e.lock(slot);
    slot.set_busy(true);
    drop(lock);
    let id = e.env.owner_of(1).unwrap();
    let mut got = Vec::new();
    e.pick(id, u64::MAX, |index| {
        got.push(index);
        true
    });
    assert_eq!(got, vec![0, 2]);
    let lock = e.lock(slot);
    slot.set_busy(false);
    drop(lock);
    check(&e);
}

#[test]
fn a_pick_takes_ages_just_ahead_of_its_clock_as_new() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    for i in 0..8 {
        e.env.now.store(2048 * i as u32, SeqCst);
        e.store(i, &runs(i as u8), Some(&1), Source::Other).unwrap();
    }
    // Stored during the pick's scan, a tick after the clock it read.
    e.env.now.store(2048 * 8 + 1, SeqCst);
    e.store(9, &runs(9), Some(&1), Source::Other).unwrap();
    e.env.now.store(2048 * 8, SeqCst);
    let id = e.env.owner_of(1).unwrap();
    let mut got = Vec::new();
    e.pick(id, 128, |index| {
        got.push(index);
        true
    });
    assert_eq!(got, vec![0]);
}

#[test]
fn the_gate_turns_entries_away_after_stop() {
    let e = engine(1);
    let gate = e.gate();
    assert!(gate.enter());
    assert!(gate.enter());
    assert!(!gate.stop());
    assert!(!gate.enter());
    assert!(!gate.exit());
    assert!(!gate.idle());
    assert!(gate.exit());
    assert!(gate.idle());
}

#[test]
fn clear_frees_everything() {
    let e = engine(4);
    e.env.cgroup(1, 0);
    for index in 0..40 {
        e.store(index, &runs(index as u8), Some(&1), Source::Other)
            .unwrap();
    }
    e.clear();
    assert_eq!(e.env.live_objects(), 0);
    assert_eq!(e.snapshot().pages, 0);
    let id = e.env.owner_of(1).unwrap();
    assert_eq!(e.owners.inspect(id).0, 1);
    check(&e);
}

#[test]
fn the_snapshot_carries_the_engine_state() {
    let e = engine(1);
    let snap = e.snapshot();
    assert_eq!(
        (snap.enabled, snap.comp_ctx_count, snap.huge_class),
        (1, 4, HUGE as u64)
    );
    assert_eq!(e.env().streams(), 4);
    let stat = e.owner_stat(None);
    assert_eq!(stat, OwnerStat::default());
}

#[test]
fn the_fake_compressor_round_trips_and_rejects_short_input() {
    let mut out = vec![0; PAGE];
    assert!(unrle(&rle(&bytes(&runs(1))), &mut out));
    assert_eq!(out, bytes(&runs(1)));
    assert!(!unrle(&[0, 1], &mut out));
}

#[test]
fn a_slot_lookup_past_the_table_finds_nothing() {
    let e = engine(1);
    assert_eq!(e.slots.len(), SLOTS_PER_LEAF);
    e.store(0, &runs(1), None, Source::Other).unwrap();
    assert!(e.slots.get(SLOTS_PER_LEAF).is_none());
    assert!(e.slots.get(usize::MAX).is_none());
    e.free(usize::MAX);
    check(&e);
}

#[test]
fn deep_cgroups_get_owners_that_follow_the_tree() {
    let e = engine(1);
    for id in 1..=12 {
        e.env.cgroup(id, id - 1);
    }
    // An ancestor with an owner already: the chain below it hangs from that owner.
    e.store(1, &runs(1), Some(&3), Source::Other).unwrap();
    e.store(0, &runs(2), Some(&12), Source::Other).unwrap();
    let owner = e.slots.get(0).unwrap().entry().owner;
    assert_eq!(Some(owner), e.env.owner_of(12));
    let mut id = owner;
    for cg in (1..=12).rev() {
        assert_eq!(Some(id), e.env.owner_of(cg), "owner of cgroup {cg}");
        id = e.owners.inspect(id).2;
    }
    assert_eq!(id, ROOT);
    assert_eq!(e.snapshot().owner_exhausted, 0);
    // A dying cgroup in the middle is passed over: its child hangs from its parent.
    e.env.cgroup(13, 6);
    e.env.cgroup(14, 13);
    e.env.kill(13);
    e.store(2, &runs(3), Some(&14), Source::Other).unwrap();
    let id = e.env.owner_of(14).unwrap();
    assert_eq!(Some(e.owners.inspect(id).2), e.env.owner_of(6));
    assert_eq!(e.env.owner_of(13), None);
    check(&e);
}

#[test]
fn a_freed_id_is_handed_out_before_a_new_one() {
    let e = engine(1);
    let ids: Vec<u16> = (0..3)
        .map(|_| {
            e.owners.hold(ROOT);
            e.owners.claim(ROOT).unwrap()
        })
        .collect();
    assert_eq!(ids, vec![1, 2, 3]);
    e.owners.offline(2);
    e.owners.put(2);
    e.owners.hold(ROOT);
    assert_eq!(e.owners.claim(ROOT), Some(2));
    e.owners.hold(ROOT);
    assert_eq!(e.owners.claim(ROOT), Some(4));
}

#[test]
fn an_owner_leaf_that_could_not_be_made_is_made_later() {
    let e = engine(1);
    // Fill the first owner leaf.
    for _ in 1..OWNERS_PER_LEAF {
        e.owners.hold(ROOT);
        e.owners.claim(ROOT).unwrap();
    }
    e.owners.leaves().fail.store(true, SeqCst);
    e.env.cgroup(1, 0);
    e.store(0, &runs(1), Some(&1), Source::Other).unwrap();
    assert_eq!(e.slots.get(0).unwrap().entry().owner, ROOT);
    assert_eq!(e.snapshot().owner_exhausted, 1);
    e.owners.leaves().fail.store(false, SeqCst);
    e.store(1, &runs(1), Some(&1), Source::Other).unwrap();
    assert_eq!(e.env.owner_of(1), Some(OWNERS_PER_LEAF as u16));
    check(&e);
}

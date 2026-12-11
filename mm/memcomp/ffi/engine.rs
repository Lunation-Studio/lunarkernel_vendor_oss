// SPDX-License-Identifier: GPL-2.0-only

//! The engine's environment on zram0: the host's pool and compression streams, page mappings,
//! memory cgroups and the owner id of each cgroup.
//!
//! The host's compression streams are per-CPU mutexes: taking one, compressing and
//! decompressing may sleep, so the engine does each with no slot lock held.
//!
//! The backing device (`ffi/engine/extent.rs`) exists with `CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK`;
//! without it no disk can be attached, so no slot is ever on one.

use core::ffi::CStr;
use core::fmt;
use core::ptr::{
    copy_nonoverlapping,
    NonNull, //
};
use core::slice;
use core::sync::atomic::{
    fence,
    AtomicU32,
    Ordering::{
        Acquire,
        SeqCst, //
    }, //
};
#[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
use core::sync::atomic::{
    AtomicPtr,
    Ordering::Release, //
};

use lunar::prelude::*;

use lunar::bindings::{
    preempt_guard_disable,
    preempt_guard_enable, //
};

use super::generated::{
    mem_cgroup,
    memcomp_cpus,
    memcomp_kmap,
    memcomp_kunmap,
    memcomp_memcg_id,
    memcomp_memcg_online,
    memcomp_memcg_parent,
    memcomp_obj_alloc,
    memcomp_page_memcg,
    memcomp_resched,
    memcomp_swapoff,
    page,
    zcomp_strm,
    zram,
    zram_comp_name,
    zram_pool_bytes,
    zram_pool_free,
    zram_pool_huge_size,
    zram_pool_read_begin,
    zram_pool_read_end,
    zram_pool_write,
    zram_stream_buffer,
    zram_stream_compress,
    zram_stream_decompress,
    zram_stream_get,
    zram_stream_local_copy,
    zram_stream_put, //
};
#[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
use super::Zram0;
use super::PAGE;
use crate::engine::owner::Owner;
use crate::engine::slot::Slot;
use crate::engine::{
    Compressed,
    Env,
    Sent, //
};
use extent::{
    Backing,
    Published,
    Read,
    Write, //
};
use table::KernelLeaves;

#[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
pub(super) mod extent;
pub(super) mod table;

/// Without writeback: no disk, so none of these values can exist.
#[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
pub(super) mod extent {
    use crate::engine::atomic::AtomicU64;
    use crate::engine::extent::Backing as Extents;
    use crate::engine::Sent;

    /// A backing device, a write or a read, of which there are none.
    pub(crate) enum Absent {}

    pub(crate) type Backing = Absent;
    pub(crate) type Write = Absent;
    pub(crate) type Read = Absent;

    impl Extents for Absent {
        fn words(&self) -> &[AtomicU64] {
            match *self {}
        }

        fn alloc(&self) -> Option<u32> {
            match *self {}
        }

        fn release(&self, _eid: u32) {
            match *self {}
        }
    }

    /// Where no disk is ever published.
    pub(crate) struct Published;

    impl Published {
        pub(crate) const fn new() -> Published {
            Published
        }

        pub(crate) fn get(&self) -> Option<&Absent> {
            None
        }
    }

    pub(crate) fn extent_of(write: &Absent) -> (u32, u16) {
        match *write {}
    }

    pub(crate) fn take(write: &Absent, _entry: u64) -> bool {
        match *write {}
    }

    pub(crate) fn each_taken(write: &Absent, _f: impl FnMut(u64)) {
        match *write {}
    }

    pub(crate) fn fill(write: &Absent, _offset: usize, _data: &[u8]) -> bool {
        match *write {}
    }

    pub(crate) fn submit(write: Absent, _len: usize, _sync: bool) -> Sent<Absent> {
        match write {}
    }

    pub(crate) fn copy(read: &Absent, _offset: usize, _dst: &mut [u8]) -> bool {
        match *read {}
    }

    pub(crate) fn restore(
        read: &mut Absent,
        _offset: usize,
        _len: usize,
        _put: impl FnOnce(&[u8]),
    ) -> bool {
        match *read {}
    }

    pub(crate) fn plug<R>(f: impl FnOnce() -> R) -> R {
        f()
    }
}

/// The compressor of new stores: zram's algorithm priority 0 (`comp_algorithm`).
const PRIMARY: u32 = 0;

/// Memory cgroup ids are 16 bits (`MEM_CGROUP_ID_MAX`).
const CGROUP_IDS: usize = 1 << 16;

/// Set in an owner map word that holds an owner id.
const VALID: u32 = 1 << 16;

/// A page that the host passed, borrowed for one call.
#[repr(C)]
pub(crate) struct Page {
    _opaque: [u8; 0],
}

impl Page {
    /// Borrows `page` as a [`Page`].
    ///
    /// # Safety
    ///
    /// `page` is a page that stays valid for `'a`.
    pub(crate) unsafe fn from_raw<'a>(page: NonNull<page>) -> &'a Page {
        // SAFETY: Page has no size, so the reference reads nothing; the caller keeps the page.
        unsafe { page.cast::<Page>().as_ref() }
    }

    pub(crate) fn as_ptr(&self) -> *mut page {
        core::ptr::from_ref(self).cast_mut().cast()
    }
}

/// A memory cgroup that the caller keeps for the call: a stored folio's charge keeps its cgroup
/// and every parent, and the offline hook runs with the cgroup held.
///
/// The cgroup id is read once, when the value is made: the cgroup core sets it to 0 when it
/// removes it, and the attach and the detach of one store must use the same owner map word.
#[derive(Clone, Copy)]
pub(crate) struct Memcg {
    memcg: NonNull<mem_cgroup>,
    id: u16,
}

impl Memcg {
    /// # Safety
    ///
    /// `memcg` stays valid for the engine call that it is passed to.
    pub(crate) unsafe fn new(memcg: NonNull<mem_cgroup>) -> Memcg {
        // SAFETY: the cgroup is valid (the caller's promise).
        let id = unsafe { memcomp_memcg_id(memcg.as_ptr()) };
        Memcg { memcg, id }
    }
}

/// A compression stream held for a read.
pub(crate) struct Stream {
    strm: NonNull<zcomp_strm>,
    prio: u32,
}

/// The environment of the engine of one zram device.
pub(crate) struct Kernel {
    /// The device; the entry points check that the host calls for this one.
    zram: NonNull<zram>,
    /// The owner id of each memory cgroup, by cgroup id: `VALID | id`, or 0 for none. The map
    /// belongs to one engine, so a new engine starts without the ids of an older one.
    owners: KVVec<AtomicU32>,
    /// The backing device, once the caller attached one.
    disk: Published,
    /// The engine of this environment, which the writes report their end to.
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    engine: AtomicPtr<Zram0>,
}

// SAFETY: the device outlives the engine (the host resets the engine before the device goes),
// and the host's pool and stream functions may be called from any CPU.
unsafe impl Send for Kernel {}

// SAFETY: as for Send; the owner map is atomics.
unsafe impl Sync for Kernel {}

impl Kernel {
    /// The environment for `zram`, whose pool and streams exist until the engine goes.
    pub(crate) fn new(zram: NonNull<zram>) -> Result<Kernel> {
        let mut owners = KVVec::with_capacity(CGROUP_IDS, GFP_KERNEL)?;
        for _ in 0..CGROUP_IDS {
            owners.push(AtomicU32::new(0), GFP_KERNEL)?;
        }
        Ok(Kernel {
            zram,
            owners,
            disk: Published::new(),
            #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
            engine: AtomicPtr::new(core::ptr::null_mut()),
        })
    }

    /// Records the engine that this environment serves, once it has its place; process context,
    /// before the engine is published.
    pub(crate) fn serve(&self, engine: &super::Zram0) {
        #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
        self.engine
            .store(core::ptr::from_ref(engine).cast_mut(), Release);
        #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
        let _ = engine;
    }

    /// The engine of this environment.
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    fn engine(&self) -> Option<&'static Zram0> {
        let engine = self.engine.load(Acquire);
        // SAFETY: serve() stored the engine that contains this environment, which lives as long
        // as the environment. The 'static reference that a write keeps (`WriteOwner::engine`) is
        // valid until reset frees the engine: the write holds the engine's gate until written()
        // returns, and reset drops the engine only after detach() drained the disk, so no `Io`,
        // and no owner of one, is left by then.
        unsafe { engine.as_ref() }
    }

    /// Attaches the backing device `disk`; returns its extents. Process context.
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    pub(crate) fn attach(&self, disk: lunar::sync::Arc<lunar::block::extent::Disk>) -> Result<u32> {
        self.disk.attach(disk)
    }

    /// Drops the backing device: reset, once the gate is idle and the slots are taken out.
    pub(crate) fn detach(&self) {
        #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
        self.disk.take();
    }

    /// Whether `zram` is the device of this environment.
    pub(crate) fn is(&self, zram: *mut zram) -> bool {
        self.zram.as_ptr() == zram
    }

    /// Writes the name of the compressor that new stores use.
    pub(crate) fn comp_name(&self, out: &mut impl fmt::Write) -> fmt::Result {
        // SAFETY: the device's names stay set while the engine exists.
        let name = unsafe { zram_comp_name(self.zram.as_ptr(), PRIMARY) };
        if name.is_null() {
            return Ok(());
        }
        // SAFETY: a non-null name is a NUL-terminated string of the device.
        let name = unsafe { CStr::from_ptr(name.cast()) };
        out.write_str(name.to_str().map_err(|_| fmt::Error)?)
    }

    /// The memory that the pool takes, in bytes.
    pub(crate) fn pool_bytes(&self) -> u64 {
        // SAFETY: the pool exists while the engine does.
        unsafe { zram_pool_bytes(self.zram.as_ptr()) }
    }

    /// The owner map word of `memcg`; `None` for a cgroup whose id is gone (0), which never
    /// gets an owner.
    fn owner_word(&self, memcg: &Memcg) -> Option<&AtomicU32> {
        (memcg.id != 0).then(|| &self.owners[usize::from(memcg.id)])
    }

    /// Calls `f` with the bytes of the object `handle` mapped, or copied into the buffer of
    /// `strm` when it spans two pages.
    fn with_object<R>(
        &self,
        strm: NonNull<zcomp_strm>,
        handle: u64,
        len: usize,
        f: impl FnOnce(*const u8) -> R,
    ) -> R {
        let zram = self.zram.as_ptr();
        assert!(len <= PAGE);
        // SAFETY: the stream is held and its local copy holds a page.
        let local = unsafe { zram_stream_local_copy(strm.as_ptr()) };
        // SAFETY: the object is live (its slot is locked) and len bytes long at most.
        let mem = unsafe { zram_pool_read_begin(zram, raw(handle), len, local) };
        let result = f(mem.cast_const().cast());
        // SAFETY: ends the read that began above, with its mapping.
        unsafe { zram_pool_read_end(zram, raw(handle), len, mem) };
        result
    }
}

impl Env for Kernel {
    type Page = Page;
    type Memcg = Memcg;
    type Disk = Backing;
    type Write = Write;
    type Read = Read;
    type Waker = ();
    type Stream = Stream;
    type Slots = KernelLeaves<Slot>;
    type Owners = KernelLeaves<Owner>;

    const PAGE: usize = PAGE;

    fn read_page<R>(&self, page: &Page, f: impl FnOnce(&[u8]) -> R) -> R {
        // SAFETY: maps the page, which the caller keeps, until the unmap below.
        let addr = unsafe { memcomp_kmap(page.as_ptr()) };
        // SAFETY: the mapping covers the page, and the swap core keeps it from changing while it
        // is written out.
        let result = f(unsafe { slice::from_raw_parts(addr.cast::<u8>(), PAGE) });
        // SAFETY: the mapping made above, the last one of this task.
        unsafe { memcomp_kunmap(addr) };
        result
    }

    fn write_page<R>(&self, page: &Page, f: impl FnOnce(&mut [u8]) -> R) -> R {
        // SAFETY: as in read_page.
        let addr = unsafe { memcomp_kmap(page.as_ptr()) };
        // SAFETY: the mapping covers the page, which the caller reads into and nobody else
        // touches meanwhile.
        let result = f(unsafe { slice::from_raw_parts_mut(addr.cast::<u8>(), PAGE) });
        // SAFETY: as in read_page.
        unsafe { memcomp_kunmap(addr) };
        result
    }

    fn compress<R>(&self, src: &[u8], f: impl FnOnce(Option<Compressed<'_>>) -> R) -> R {
        let zram = self.zram.as_ptr();
        // SAFETY: the device has its primary streams while the engine exists; may sleep, and the
        // engine holds no slot lock here.
        let Some(strm) = NonNull::new(unsafe { zram_stream_get(zram, PRIMARY) }) else {
            return f(None);
        };
        let strm = strm.as_ptr();
        let src = src.as_ptr().cast();
        let mut len = 0;
        // SAFETY: src is one page and the stream is held.
        let ret = unsafe { zram_stream_compress(zram, PRIMARY, strm, src, &mut len) };
        let out = (ret == 0).then(|| {
            // SAFETY: the result is len bytes in the stream's buffer, which stays while the
            // stream is held.
            let data = unsafe {
                slice::from_raw_parts(zram_stream_buffer(strm).cast::<u8>(), len as usize)
            };
            Compressed {
                data,
                algo: PRIMARY as u8,
            }
        });
        let result = f(out);
        // SAFETY: puts the stream got above.
        unsafe { zram_stream_put(strm) };
        result
    }

    fn algo(&self) -> u8 {
        PRIMARY as u8
    }

    fn stream<R>(&self, algo: u8, f: impl FnOnce(Option<&Stream>) -> R) -> R {
        let zram = self.zram.as_ptr();
        let prio = u32::from(algo);
        // SAFETY: the device's names stay set while the engine exists; out of range or unset,
        // the name is null, and a priority with a name has streams.
        if unsafe { zram_comp_name(zram, prio) }.is_null() {
            return f(None);
        }
        // SAFETY: as above; may sleep, and the engine holds no slot lock here.
        let Some(strm) = NonNull::new(unsafe { zram_stream_get(zram, prio) }) else {
            return f(None);
        };
        let result = f(Some(&Stream { strm, prio }));
        // SAFETY: puts the stream got above.
        unsafe { zram_stream_put(strm.as_ptr()) };
        result
    }

    fn fetch(&self, stream: &Stream, handle: u64, len: usize) {
        self.with_object(stream.strm, handle, len, |mem| {
            // SAFETY: as in with_object, the local copy holds a page.
            let local = unsafe { zram_stream_local_copy(stream.strm.as_ptr()) }.cast::<u8>();
            if mem != local.cast_const() {
                // SAFETY: mem maps len bytes of the object; the local copy is another buffer.
                unsafe { copy_nonoverlapping(mem, local, len) };
            }
        });
    }

    fn decompress(&self, stream: &Stream, len: usize, page: &Page) -> bool {
        // SAFETY: as in fetch.
        let src = unsafe { zram_stream_local_copy(stream.strm.as_ptr()) };
        // SAFETY: as in write_page.
        let dst = unsafe { memcomp_kmap(page.as_ptr()) };
        // SAFETY: src holds the len bytes that fetch copied, dst maps the page, and the stream
        // of this priority is held; may sleep, and the engine holds no slot lock here.
        let ret = unsafe {
            zram_stream_decompress(
                self.zram.as_ptr(),
                stream.prio,
                stream.strm.as_ptr(),
                src,
                len as u32,
                dst,
            )
        };
        // SAFETY: as in read_page.
        unsafe { memcomp_kunmap(dst) };
        ret == 0
    }

    fn streams(&self) -> usize {
        // SAFETY: reads the possible CPU count.
        unsafe { memcomp_cpus() as usize }
    }

    fn huge_class(&self) -> usize {
        // SAFETY: the pool exists while the engine does.
        unsafe { zram_pool_huge_size(self.zram.as_ptr()) }
    }

    fn alloc(&self, len: usize, wait: bool) -> Option<u64> {
        // SAFETY: the pool exists while the engine does; without wait the call does not sleep.
        let handle = unsafe { memcomp_obj_alloc(self.zram.as_ptr(), len, wait) };
        (handle != 0).then_some(handle as u64)
    }

    fn write_object(&self, handle: u64, data: &[u8]) {
        let data_ptr = data.as_ptr().cast();
        // SAFETY: the object is the caller's and at least data.len() bytes long.
        unsafe { zram_pool_write(self.zram.as_ptr(), raw(handle), data_ptr, data.len()) }
    }

    fn read_object<R>(
        &self,
        stream: &Stream,
        handle: u64,
        len: usize,
        f: impl FnOnce(&[u8]) -> R,
    ) -> R {
        self.with_object(stream.strm, handle, len, |mem| {
            // SAFETY: mem maps len bytes of the object until the read ends.
            f(unsafe { slice::from_raw_parts(mem, len) })
        })
    }

    fn drop_object(&self, handle: u64) {
        // SAFETY: the object is the caller's; the free does not sleep.
        unsafe { zram_pool_free(self.zram.as_ptr(), raw(handle)) }
    }

    fn disk(&self) -> Option<&Backing> {
        self.disk.get()
    }

    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    fn write(&self, disk: &Backing, eid: u32, owner: u16) -> Option<Write> {
        extent::write(self.engine()?, disk, eid, owner)
    }

    #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
    fn write(&self, disk: &Backing, _eid: u32, _owner: u16) -> Option<Write> {
        match *disk {}
    }

    fn extent_of(&self, write: &Write) -> (u32, u16) {
        extent::extent_of(write)
    }

    fn take(&self, write: &Write, entry: u64) -> bool {
        extent::take(write, entry)
    }

    fn each_taken(&self, write: &Write, f: impl FnMut(u64)) {
        extent::each_taken(write, f);
    }

    fn fill(&self, write: &Write, offset: usize, data: &[u8]) -> bool {
        extent::fill(write, offset, data)
    }

    fn submit(&self, write: Write, len: usize, sync: bool) -> Sent<Write> {
        extent::submit(write, len, sync)
    }

    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    fn read(&self, disk: &Backing, eid: u32, offset: usize, len: usize) -> Option<Read> {
        extent::read(disk, eid, offset, len)
    }

    #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
    fn read(&self, disk: &Backing, _eid: u32, _offset: usize, _len: usize) -> Option<Read> {
        match *disk {}
    }

    fn copy(&self, read: &mut Read, offset: usize, dst: &mut [u8]) -> bool {
        extent::copy(read, offset, dst)
    }

    fn load(&self, stream: &Stream, read: &mut Read, offset: usize, len: usize) -> bool {
        // SAFETY: the stream is held and its local copy holds a page, which decompress reads.
        let local = unsafe { zram_stream_local_copy(stream.strm.as_ptr()) }.cast::<u8>();
        // SAFETY: the local copy is a page that only the holder of the stream uses.
        let local = unsafe { slice::from_raw_parts_mut(local, PAGE) };
        local
            .get_mut(..len)
            .is_some_and(|dst| extent::copy(read, offset, dst))
    }

    fn restore(&self, read: &mut Read, offset: usize, len: usize, handle: u64) -> bool {
        extent::restore(read, offset, len, |data| self.write_object(handle, data))
    }

    fn plug<R>(&self, f: impl FnOnce() -> R) -> R {
        extent::plug(f)
    }

    fn packed(&self) {
        super::pack_delay();
    }

    fn waker(&self) {}

    fn wake(_waker: ()) {
        super::drained();
    }

    fn owner(&self, memcg: &Memcg) -> Option<u16> {
        let word = self.owner_word(memcg)?.load(Acquire);
        (word & VALID != 0).then_some(word as u16)
    }

    // A cgroup without an id fails as if it had an owner; the engine then drops its new id.
    fn attach(&self, memcg: &Memcg, id: u16) -> Result<(), u16> {
        let word = self.owner_word(memcg).ok_or(0u16)?;
        let result = word.compare_exchange(0, VALID | u32::from(id), SeqCst, SeqCst);
        // Fully ordered: the store's online check after a successful attach must not be read
        // before the attach is seen (a SeqCst exchange alone does not order a later plain load).
        fence(SeqCst);
        result.map(|_| ()).map_err(|word| word as u16)
    }

    fn detach(&self, memcg: &Memcg, id: u16) -> bool {
        let Some(word) = self.owner_word(memcg) else {
            return false;
        };
        let result = word.compare_exchange(VALID | u32::from(id), 0, SeqCst, SeqCst);
        // Fully ordered, as attach.
        fence(SeqCst);
        result.is_ok()
    }

    fn parent(&self, memcg: &Memcg) -> Option<Memcg> {
        // SAFETY: the cgroup is valid.
        let parent = NonNull::new(unsafe { memcomp_memcg_parent(memcg.memcg.as_ptr()) })?;
        // SAFETY: a cgroup keeps its parent, so the parent lives as long as the child.
        Some(unsafe { Memcg::new(parent) })
    }

    fn online(&self, memcg: &Memcg) -> bool {
        // SAFETY: the cgroup is valid.
        unsafe { memcomp_memcg_online(memcg.memcg.as_ptr()) }
    }

    fn now(&self) -> u16 {
        (lunar::time::boot_ms() / 1000) as u16
    }

    // swapoff marks its process around try_to_unuse() (set_current_oom_origin()), so a read
    // by a swapoff of another swap device counts too, and so does a KSM unmerge, which sets
    // the same flag.
    fn swapoff(&self) -> bool {
        // SAFETY: reads a flag of the current process.
        unsafe { memcomp_swapoff() }
    }

    fn preempt_off(&self) {
        // SAFETY: paired with one preempt_on by the engine's lock guard on the same task.
        unsafe { preempt_guard_disable() }
    }

    fn preempt_on(&self) {
        // SAFETY: undoes one preempt_off of this task.
        unsafe { preempt_guard_enable() }
    }

    fn relax(&self) {
        core::hint::spin_loop();
    }

    fn resched(&self) {
        // SAFETY: the engine calls this only where it may sleep.
        unsafe { memcomp_resched() }
    }
}

/// The memory cgroup of a page that the host writes, if it has one that the page's charge
/// keeps.
pub(crate) fn page_memcg(page: &Page) -> Option<Memcg> {
    // SAFETY: the page is valid for the call.
    let memcg = NonNull::new(unsafe { memcomp_page_memcg(page.as_ptr()) })?;
    // SAFETY: the helper returns only the cgroup of a folio's own charge, which keeps the cgroup
    // and its parents while the host writes the page.
    Some(unsafe { Memcg::new(memcg) })
}

/// A pool handle as the host's `unsigned long`.
fn raw(handle: u64) -> c_ulong {
    handle as c_ulong
}

// SPDX-License-Identifier: GPL-2.0

//! The page cache of a file as a vendor cache policy sees it: walking the folios of a mapping,
//! the inode and the opened file behind it, and the marks that GKI leaves to vendor code on
//! folios (the OEM page flags) and inodes (the top bits of `i_state`). android16-6.12 only.
//!
//! ```ignore
//! // C: f = fdget(fd); inode = file_inode(fd_file(f));
//! // C: spin_lock(&inode->i_lock); inode->i_state |= 1U << 28; spin_unlock(&inode->i_lock);
//! // C: folio_batch_init(&fbatch); index = 0;
//! // C: while (find_get_entries(inode->i_mapping, &index, ULONG_MAX, &fbatch, indices)) {
//! // C:         for each folio: if (folio_memcg(folio) == memcg && folio_isolate_lru(folio)) ..
//! // C:         folio_batch_release(&fbatch);
//! // C: }
//! // C: fdput(f);
//! let file = File::get(fd)?;
//! let inode = file.cache_inode().ok_or(EBADF)?;
//! inode.change_oem_bits(0, 1);
//! for batch in inode.mapping().walk(0..=usize::MAX) {
//!     for folio in batch.iter() {
//!         if folio.charged_to(memcg) {
//!             if let Some(isolated) = folio.isolate() { .. }
//!         }
//!     }
//! }
//! ```
//!
//! Walks and isolation run in task context: a batch takes the RCU read lock and drops its folio
//! references when it drops, and isolation takes the LRU lock with interrupts off.

use crate::bindings;
use crate::cgroup::MemCgroup;
use crate::error::{
    code::EBADF,
    Result, //
};
use crate::lru::{
    isolated,
    IsolatedFolio, //
};
use crate::mm::{
    AddressSpace,
    File,
    Folio, //
};
use crate::sync::aref::{
    ARef,
    AlwaysRefCounted, //
};
use core::ops::RangeInclusive;
use core::ptr::NonNull;
use kernel::types::Opaque;

/// The most entries that one step of a [`Walk`] looks at (C `PAGEVEC_SIZE`): a [`Batch`] holds
/// at most this many folios.
pub const BATCH: usize = bindings::LUNAR_CACHE_BATCH as usize;

/// The page flags that GKI leaves to vendor code (C `PG_oem_reserved_1` to `_4`). Each one
/// belongs to whichever vendor feature uses it; the kernel never reads them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OemFlag {
    /// `PG_oem_reserved_1`.
    Reserved1,
    /// `PG_oem_reserved_2`.
    Reserved2,
    /// `PG_oem_reserved_3`.
    Reserved3,
    /// `PG_oem_reserved_4`.
    Reserved4,
}

impl OemFlag {
    fn nr(self) -> u32 {
        match self {
            Self::Reserved1 => 0,
            Self::Reserved2 => 1,
            Self::Reserved3 => 2,
            Self::Reserved4 => 3,
        }
    }
}

/// Whether the memory controller is off (`cgroup_disable=memory`, C `mem_cgroup_disabled()`).
///
/// ```ignore
/// // C: if (mem_cgroup_disabled()) return 0;
/// if lunar::page_cache::memcg_disabled() { return Ok(()); }
/// ```
pub fn memcg_disabled() -> bool {
    // SAFETY: reads a static key; any context.
    unsafe { bindings::memcg_disabled() }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Folio {
    fn ptr(&self) -> *mut bindings::folio {
        core::ptr::from_ref(self).cast_mut().cast()
    }

    /// Whether `flag` is set on the folio (C `folio_test_oem_reserved_N()`).
    ///
    /// ```ignore
    /// // C: if (folio_test_oem_reserved_4(folio)) ..
    /// if folio.has_oem(OemFlag::Reserved4) { .. }
    /// ```
    pub fn has_oem(&self, flag: OemFlag) -> bool {
        // SAFETY: the borrow keeps a reference; an atomic bit test of the folio's flags.
        unsafe { bindings::folio_test_oem(self.ptr(), flag.nr()) }
    }

    /// Sets `flag` on the folio, atomically (C `folio_set_oem_reserved_N()`).
    pub fn set_oem(&self, flag: OemFlag) {
        // SAFETY: the borrow keeps a reference; an atomic set of a bit the kernel never reads.
        unsafe { bindings::folio_set_oem(self.ptr(), flag.nr()) };
    }

    /// Clears `flag` on the folio, atomically (C `folio_clear_oem_reserved_N()`).
    pub fn clear_oem(&self, flag: OemFlag) {
        // SAFETY: the borrow keeps a reference; an atomic clear of a bit the kernel never reads.
        unsafe { bindings::folio_clear_oem(self.ptr(), flag.nr()) };
    }

    /// The word in `folio->private`, as a number: what it means belongs to whoever stored it.
    ///
    /// ```ignore
    /// // C: level = (unsigned long)folio->private;
    /// let level = folio.private();
    /// ```
    pub fn private(&self) -> usize {
        // SAFETY: the borrow keeps a reference; reads one word.
        unsafe { bindings::folio_private(self.ptr()) as usize }
    }

    /// Stores `value` in `folio->private`, as a number.
    ///
    /// ```ignore
    /// // C: folio->private = (void *)level;
    /// // SAFETY: the folio is on its way into the page cache; nothing else uses its private.
    /// unsafe { folio.set_private(level) };
    /// ```
    ///
    /// # Safety
    ///
    /// No one else uses the folio's private field until the caller stores 0 back: a filesystem
    /// keeps its own data there (`PG_private`), and some read it without that flag. A folio
    /// that `filemap_add_folio()` is adding, between its vendor hook and the charge hook, is
    /// still the caller's alone.
    pub unsafe fn set_private(&self, value: usize) {
        // SAFETY: the borrow keeps a reference; the caller owns the private field.
        unsafe { bindings::folio_set_private(self.ptr(), value as *mut crate::ffi::c_void) };
    }

    /// Whether the folio is charged to `memcg` now (C `folio_memcg(folio) == memcg`): only the
    /// addresses are compared, and the answer may be stale at once unless the folio is locked
    /// and off the LRU.
    ///
    /// ```ignore
    /// // C: if (folio_memcg(folio) == memcg) ..
    /// if folio.charged_to(memcg) { .. }
    /// ```
    pub fn charged_to(&self, memcg: &MemCgroup) -> bool {
        // SAFETY: both borrows keep their objects; the helper reads the folio's memcg under RCU.
        unsafe { bindings::folio_charged_to(self.ptr(), memcg.as_ptr()) }
    }

    /// Takes the folio off its LRU with a reference of its own (C `folio_isolate_lru()`);
    /// `None` when it is not on an LRU or another task is taking it off. Task context with
    /// interrupts on: with them off it warns once and gives `None`.
    ///
    /// ```ignore
    /// // C: if (folio_isolate_lru(folio)) { ..; folio_putback_lru(folio); }
    /// if let Some(isolated) = folio.isolate() { .. }
    /// ```
    pub fn isolate(&self) -> Option<IsolatedFolio> {
        // SAFETY: the borrow keeps a reference to the folio; on success the folio is off the
        // LRU with a new reference, which the returned value owns.
        unsafe { bindings::folio_isolate(self.ptr()).then(|| isolated(self.ptr())) }
    }
}

/// An inode (`struct inode`), borrowed while its caller keeps it live.
#[repr(transparent)]
pub struct Inode(Opaque<bindings::inode>);

impl Inode {
    /// Borrows the inode at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and the inode stays live for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::inode) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the inode for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The four bits of `i_state` from bit 28 up, shifted down: no kernel flag uses them,
    /// vendor code marks inodes with them. Read without the inode lock, as C does.
    ///
    /// ```ignore
    /// // C: level_bits = (inode->i_state >> 28) & 7;
    /// let level_bits = inode.oem_bits() & 7;
    /// ```
    pub fn oem_bits(&self) -> u32 {
        // SAFETY: the borrow keeps the inode; one word read.
        unsafe { bindings::inode_oem(self.0.get()) }
    }

    /// Clears the OEM bits in `clear`, then sets those in `set`, under the inode lock (C
    /// `spin_lock(&inode->i_lock)`); bits above the four are ignored.
    ///
    /// ```ignore
    /// // C: spin_lock(&inode->i_lock);
    /// // C: inode->i_state &= ~(7U << 28);
    /// // C: inode->i_state |= 1U << 28;
    /// // C: spin_unlock(&inode->i_lock);
    /// inode.change_oem_bits(7, 1);
    /// ```
    pub fn change_oem_bits(&self, clear: u32, set: u32) {
        // SAFETY: the borrow keeps the inode; the helper changes only the OEM bits, under
        // i_lock.
        unsafe { bindings::inode_set_oem(self.0.get(), clear, set) };
    }

    /// The inode's page cache (C `inode->i_mapping`).
    ///
    /// ```ignore
    /// // C: mapping = inode->i_mapping;
    /// let mapping = inode.mapping();
    /// ```
    pub fn mapping(&self) -> &AddressSpace {
        // SAFETY: a live inode always points to a mapping that lives as long as it does.
        unsafe { AddressSpace::from_raw(bindings::inode_mapping(self.0.get())) }
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl AddressSpace {
    /// The inode that owns the mapping (C `mapping->host`); `None` for a mapping without one.
    ///
    /// ```ignore
    /// // C: if (!mapping->host) return; inode = mapping->host;
    /// let Some(inode) = mapping.host() else { return };
    /// ```
    pub fn host(&self) -> Option<&Inode> {
        // SAFETY: the borrow keeps the mapping and so its inode; one field read.
        let host = unsafe { bindings::mapping_host(self.as_ptr()) };
        // SAFETY: a mapping's host lives at least as long as the mapping.
        NonNull::new(host).map(|host| unsafe { Inode::from_raw(host.as_ptr()) })
    }

    /// Whether the mapping holds no page, shadow or swap entry (C `mapping_empty()`).
    ///
    /// ```ignore
    /// // C: if (mapping_empty(mapping)) return;
    /// if mapping.is_empty() { return; }
    /// ```
    pub fn is_empty(&self) -> bool {
        // SAFETY: the borrow keeps the mapping; reads the xarray head.
        unsafe { bindings::mapping_empty(self.as_ptr()) }
    }

    /// Walks the folios of the mapping at the page indexes in `pages`, in index order and each
    /// once, a batch at a time (C `find_get_entries()` with `folio_batch_release()`).
    ///
    /// ```ignore
    /// // C: index = start;
    /// // C: while (find_get_entries(mapping, &index, end, &fbatch, indices)) {
    /// // C:         for each folio in fbatch, skipping xa_is_value() entries: ..
    /// // C:         folio_batch_release(&fbatch);
    /// // C: }
    /// for batch in mapping.walk(start..=end) {
    ///     for folio in batch.iter() { .. }
    /// }
    /// ```
    pub fn walk(&self, pages: RangeInclusive<usize>) -> Walk<'_> {
        Walk {
            mapping: self,
            state: bindings::lunar_cache_walk {
                index: *pages.start() as _,
                end: *pages.end() as _,
                done: pages.is_empty(),
            },
        }
    }
}

/// A walk over the page cache of one mapping; see [`AddressSpace::walk`].
pub struct Walk<'a> {
    mapping: &'a AddressSpace,
    state: bindings::lunar_cache_walk,
}

impl Iterator for Walk<'_> {
    type Item = Batch;

    /// Takes references to the folios among the next 31 entries (C `PAGEVEC_SIZE`; shadow and
    /// swap entries count but are left out), under the RCU read lock; `None` once no entry is
    /// left. A batch can be empty.
    fn next(&mut self) -> Option<Batch> {
        let mut folios = [core::ptr::null_mut(); bindings::LUNAR_CACHE_BATCH as usize];
        // SAFETY: the borrow keeps the mapping; the state belongs to this walk; folios has room
        // for LUNAR_CACHE_BATCH entries.
        let nr = unsafe {
            bindings::cache_find(self.mapping.as_ptr(), &mut self.state, folios.as_mut_ptr())
        };
        let len = usize::try_from(nr).ok()?;
        Some(Batch { folios, len })
    }
}

/// Folios of one walk step, each with a reference that the batch drops when it drops (C
/// `folio_batch_release()`); task context.
pub struct Batch {
    folios: [*mut bindings::folio; bindings::LUNAR_CACHE_BATCH as usize],
    len: usize,
}

impl Batch {
    /// The folios, in index order.
    ///
    /// ```ignore
    /// // C: for (i = 0; i < folio_batch_count(&fbatch); i++) { folio = fbatch.folios[i]; .. }
    /// for folio in batch.iter() { .. }
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = &Folio> {
        self.folios[..self.len].iter().map(|&folio| {
            // SAFETY: the batch holds a reference to each of its folios while it is borrowed.
            unsafe { Folio::from_raw(folio) }
        })
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        for &folio in &self.folios[..self.len] {
            // SAFETY: drops the reference that the walk took for this batch.
            unsafe { bindings::folio_put(folio) };
        }
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl File {
    fn ptr(&self) -> *mut bindings::file {
        core::ptr::from_ref(self).cast_mut().cast()
    }

    /// Takes a reference to the file open at `fd` in the current task (C `fget()`); `EBADF`
    /// when none is.
    ///
    /// ```ignore
    /// // C: file = fget(fd); if (!file) return -EBADF; ..; fput(file);
    /// let file = File::get(fd)?;
    /// ```
    pub fn get(fd: u32) -> Result<ARef<File>> {
        // SAFETY: looks up the current task's file table; returns a referenced file or NULL.
        let file = NonNull::new(unsafe { bindings::fget(fd) }).ok_or(EBADF)?;
        // SAFETY: fget took the reference that the ARef now owns.
        Ok(unsafe { ARef::from_raw(file.cast()) })
    }

    /// The inode whose page cache reads of a regular file go to: for an overlayfs file, the
    /// file that overlayfs opened underneath, through every layer. `None` for an `O_PATH` file
    /// or one that is not regular.
    ///
    /// ```ignore
    /// // C: inode = file_inode(file); while (overlayfs) inode = file_inode(real file);
    /// let inode = file.cache_inode().ok_or(EBADF)?;
    /// ```
    pub fn cache_inode(&self) -> Option<&Inode> {
        // SAFETY: the borrow keeps the file open, and an open overlayfs file keeps the files it
        // opened underneath; the inode lives as long as the file that holds it.
        let inode = unsafe { bindings::file_cache_inode(self.ptr()) };
        // SAFETY: as above, the inode lives as long as this borrow.
        NonNull::new(inode).map(|inode| unsafe { Inode::from_raw(inode.as_ptr()) })
    }
}

// SAFETY: get_file() and fput() keep the file's reference count; the file stays allocated while
// any reference is held.
unsafe impl AlwaysRefCounted for File {
    fn inc_ref(&self) {
        // SAFETY: the borrow proves a reference exists.
        unsafe { bindings::get_file(self.ptr()) };
    }

    unsafe fn dec_ref(obj: NonNull<Self>) {
        // SAFETY: the caller gives up one reference it owns.
        unsafe { bindings::fput(obj.cast().as_ptr()) };
    }
}

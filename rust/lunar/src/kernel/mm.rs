// SPDX-License-Identifier: GPL-2.0

//! Page geometry, memory counters and borrowed folio queries; no LRU mutation is exposed.

use crate::{
    bindings,
    cgroup::MemCgroup, //
};
use core::{
    marker::PhantomData,
    mem::{
        offset_of,
        size_of, //
    }, //
};
use kernel::{
    error::code::EINVAL,
    prelude::*,
    types::Opaque, //
};

pub use kernel::page::{
    PAGE_MASK,
    PAGE_SHIFT,
    PAGE_SIZE, //
};

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
pub use crate::page::{
    noio,
    Page, //
};

const _: () = {
    assert!(
        size_of::<bindings::readahead_control>()
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_RACTL_SIZE as usize
    );
    assert!(
        offset_of!(bindings::readahead_control, ra)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_RACTL_RA as usize
    );
    assert!(
        offset_of!(bindings::readahead_control, mapping)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_RACTL_MAPPING as usize
    );
    assert!(
        size_of::<bindings::file_ra_state>()
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_RA_SIZE as usize
    );
    assert!(
        offset_of!(bindings::file_ra_state, ra_pages)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_RA_PAGES as usize
    );
    assert!(
        size_of::<bindings::address_space>()
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_MAPPING_SIZE as usize
    );
    assert!(
        offset_of!(bindings::address_space, host)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_MAPPING_HOST as usize
    );
    assert!(
        size_of::<bindings::inode>()
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_INODE_SIZE as usize
    );
    assert!(
        offset_of!(bindings::inode, i_sb)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_INODE_SB as usize
    );
    assert!(
        size_of::<bindings::super_block>()
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_SB_SIZE as usize
    );
    assert!(
        offset_of!(bindings::super_block, s_magic)
            == bindings::lunar_hook_layout_LUNAR_LAYOUT_SB_MAGIC as usize
    );
};

/// A readahead control borrowed for one hook invocation, with its file/mapping live.
#[repr(transparent)]
pub struct ReadaheadControl(Opaque<bindings::readahead_control>);

impl ReadaheadControl {
    /// Creates a callback-local borrow from the C readahead caller.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and live for `'a`; its mapping, inode, superblock
    /// and optional ra remain live. The caller does not mutate the control during the borrow.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::readahead_control) -> &'a Self {
        // SAFETY: the caller establishes the lifetime and Opaque is transparent.
        unsafe { &*ptr.cast() }
    }

    /// Samples `ra_pages`; zero for an absent ra. Concurrent fadvise remains C READ_ONCE.
    pub fn ra_pages(&self) -> u32 {
        // SAFETY: the control is stable during this callback. Only addresses into the
        // shared f_ra are formed; the mutable integer is sampled by the existing C helper.
        unsafe {
            let ra = (*self.0.get()).ra;
            if ra.is_null() {
                0
            } else {
                bindings::shim_read_uint(core::ptr::addr_of!((*ra).ra_pages))
            }
        }
    }

    /// Reads the filesystem magic after checking each pointer for null.
    pub fn sb_magic(&self) -> Option<crate::ffi::c_ulong> {
        // SAFETY: the control's owner keeps this immutable pointer chain and superblock
        // live throughout the callback. No Rust references to shared C structs are made.
        unsafe {
            let mapping = (*self.0.get()).mapping;
            if mapping.is_null() {
                return None;
            }
            let inode = (*mapping).host;
            if inode.is_null() {
                return None;
            }
            let sb = (*inode).i_sb;
            if sb.is_null() {
                None
            } else {
                Some((*sb).s_magic)
            }
        }
    }
}

/// A shared file readahead state, borrowed for one callback without exposing its fields.
#[repr(transparent)]
pub struct FileRaState(Opaque<bindings::file_ra_state>);

impl FileRaState {
    /// Borrows a live shared readahead state.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and remains live for `'a`; its C owner permits order writes.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::file_ra_state) -> &'a Self {
        // SAFETY: the caller keeps the C state live; Opaque allows its interior mutation.
        unsafe { &*ptr.cast() }
    }

    /// Clears the folio order through C, using DEFINE_RA_MMAP_MISS on 6.12.
    pub fn clear_order(&self) {
        // SAFETY: the borrowed state is live and this shared write uses C semantics.
        unsafe { bindings::ra_clear_order(self.0.get()) };
    }
}

/// A fault context borrowed for one invocation; no mutable fields are exposed.
#[repr(transparent)]
pub struct VmFault(Opaque<bindings::vm_fault>);

impl VmFault {
    /// Creates a callback-local borrow.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and live for `'a` under the fault caller's protection.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::vm_fault) -> &'a Self {
        // SAFETY: caller establishes the fault context's lifetime and Opaque is transparent.
        unsafe { &*ptr.cast() }
    }
}

/// Write access to the three shared readaround fields, without Rust references to f_ra.
pub struct Readaround<'a> {
    start: *mut crate::ffi::c_ulong,
    size: *mut u32,
    async_size: *mut u32,
    _borrow: PhantomData<&'a FileRaState>,
}

impl Readaround<'_> {
    /// Constructs an access token for the three outputs supplied by the C hook.
    ///
    /// # Safety
    ///
    /// All pointers are non-NULL, aligned and writable for the token's lifetime;
    /// concurrent accesses obey the C file_ra_state protocol. They need not be exclusive.
    #[doc(hidden)]
    pub unsafe fn from_raw(
        start: *mut crate::ffi::c_ulong,
        size: *mut u32,
        async_size: *mut u32,
    ) -> Self {
        Self {
            start,
            size,
            async_size,
            _borrow: PhantomData,
        }
    }

    /// Stores `start`, `size` and `async_size` in that order without taking a lock.
    pub fn store(&self, start: crate::ffi::c_ulong, size: u32, async_size: u32) {
        // SAFETY: the hook adapter guarantees the output addresses for this token's lifetime.
        unsafe {
            bindings::ra_store_readaround(
                self.start,
                self.size,
                self.async_size,
                start,
                size,
                async_size,
            )
        };
    }
}

/// Runs the kernel's exported shrink_slab while retaining the optional memcg borrow.
///
/// Process context only; may reclaim and sleep. Invalid node/priority is EINVAL.
/// Priorities 0..=12 are the reclaim range; the check prevents invalid C shifts.
/// The supported GKI configurations have one node. NUMA returns ENODEV until
/// a node-lifetime guard can cover reclaim across concurrent memory hotplug.
pub fn shrink_slab(
    gfp: bindings::gfp_t,
    nid: i32,
    memcg: Option<&MemCgroup>,
    priority: i32,
) -> Result<usize> {
    if cfg!(CONFIG_NUMA) {
        return Err(ENODEV);
    }
    if nid < 0 || nid as u32 >= bindings::MAX_NUMNODES || !(0..=12).contains(&priority) {
        return Err(EINVAL);
    }
    // SAFETY: node and priority are in range and a non-NULL memcg is protected by a
    // counted borrow. NULL requests global reclaim, as in the kernel's callers.
    Ok(unsafe {
        bindings::shrink_slab(
            gfp,
            nid,
            memcg.map_or(core::ptr::null_mut(), MemCgroup::as_ptr),
            priority,
        )
    })
}

/// Looks for a matching executable file mapping, in ascending VMA order.
///
/// The predicate runs under the mm's read lock and must obey mmap lock ordering.
/// A path resolution error ends the walk. Call in process context.
pub fn any_executable_path<const N: usize>(
    task: &crate::task::Task,
    mut matches: impl FnMut(&[u8]) -> bool,
) -> bool {
    use core::ptr::{addr_of_mut, NonNull};
    use kernel::{bindings as raw, error::from_err_ptr};

    struct LockedMm {
        mm: NonNull<raw::mm_struct>,
        semaphore: *mut raw::rw_semaphore,
    }

    impl Drop for LockedMm {
        #[inline]
        fn drop(&mut self) {
            // SAFETY: Both the read lock and the mm reference belong to this guard.
            unsafe {
                raw::up_read(self.semaphore);
                raw::mmput(self.mm.as_ptr());
            }
        }
    }

    // SAFETY: The borrowed task is live. get_task_mm returns an owned mm reference or null.
    let Some(mm) = NonNull::new(unsafe { raw::get_task_mm(task.as_ptr()) }) else {
        return false;
    };
    // SAFETY: The reference keeps the mmap lock and Maple tree live throughout the walk.
    let (semaphore, tree) = unsafe {
        let fields = addr_of_mut!((*mm.as_ptr()).__bindgen_anon_1);
        (
            addr_of_mut!((*fields).mmap_lock),
            addr_of_mut!((*fields).mm_mt),
        )
    };
    let mut cursor = raw::ma_state {
        tree,
        max: usize::MAX,
        status: raw::maple_status_ma_start,
        store_type: raw::store_type_wr_invalid,
        ..Default::default()
    };
    let mut path = [0u8; N];
    // SAFETY: mm is live; the caller is in process context without this mmap lock.
    unsafe { raw::down_read(semaphore) };
    let _guard = LockedMm { mm, semaphore };

    loop {
        // SAFETY: The initialized cursor walks this mm's VMA tree under its mmap read lock.
        let vma = unsafe { raw::mas_find(&mut cursor, usize::MAX) };
        let Some(vma) = NonNull::new(vma.cast::<raw::vm_area_struct>()) else {
            return false;
        };
        // SAFETY: The read lock keeps the selected VMA and its file live and stable.
        let name = unsafe {
            let vma = vma.as_ptr();
            let file = (*vma).vm_file;
            if file.is_null() || (*vma).__bindgen_anon_2.vm_flags & raw::VM_EXEC as usize == 0 {
                continue;
            }
            raw::d_path(
                crate::compat::file_path(file),
                path.as_mut_ptr().cast(),
                i32::try_from(N).unwrap_or(i32::MAX),
            )
        };
        let Ok(name) = from_err_ptr(name) else {
            return false;
        };
        // SAFETY: A successful d_path returns a terminated string. strnlen bounds the borrowed
        // prefix, which remains valid until the next iteration reuses the buffer.
        let prefix = unsafe {
            core::slice::from_raw_parts(name.cast::<u8>(), raw::strnlen(name, N as _) as usize)
        };
        if matches(prefix) {
            return true;
        }
    }
}

/// Approximate global VM counters. No caller-held lock is required.
pub mod stat {
    use crate::bindings;

    /// Node counters that this shared layer exposes, using named values rather than raw indices.
    #[derive(Copy, Clone)]
    pub enum NodeStatItem {
        /// Inactive file pages.
        InactiveFile,
    }

    /// Zone counters that this shared layer exposes.
    #[derive(Copy, Clone)]
    pub enum ZoneStatItem {
        /// Free pages.
        FreePages,
    }

    /// A node counter with negative transient values clamped to zero, as in C.
    pub fn global_node_page_state(item: NodeStatItem) -> usize {
        let NodeStatItem::InactiveFile = item;
        // SAFETY: the named enum maps to a valid counter; helper reads it atomically.
        unsafe { bindings::shim_node_stat(bindings::node_stat_item_NR_INACTIVE_FILE) }
    }

    /// A raw node counter, preserving negative transient values.
    pub fn global_node_page_state_raw(item: NodeStatItem) -> isize {
        let NodeStatItem::InactiveFile = item;
        // SAFETY: the named enum maps to a valid counter; helper reads it atomically.
        unsafe { bindings::shim_node_stat_raw(bindings::node_stat_item_NR_INACTIVE_FILE) }
    }

    /// A zone counter with negative transient values clamped to zero.
    pub fn global_zone_page_state(item: ZoneStatItem) -> usize {
        let ZoneStatItem::FreePages = item;
        // SAFETY: the named enum maps to a valid counter; helper reads it atomically.
        unsafe { bindings::shim_zone_stat(bindings::zone_stat_item_NR_FREE_PAGES) }
    }

    /// The raw available swap-page counter.
    pub fn nr_swap_pages() -> isize {
        // SAFETY: reads an atomic global; no lock required.
        unsafe { bindings::shim_nr_swap_pages() }
    }

    /// Sum of each zone's high watermark, including boost; zero for an absent node.
    pub fn high_wmark_sum(nid: i32) -> u64 {
        // SAFETY: the helper validates the node before accessing its zones.
        unsafe { bindings::shim_high_wmark_sum(nid) }
    }

    /// The pages that the buddy allocator manages (C `totalram_pages()`).
    pub fn totalram_pages() -> usize {
        // SAFETY: the helper reads an atomic global; no lock required.
        unsafe { bindings::totalram_pages() as usize }
    }

    /// An estimate of the pages that can be allocated without swapping (C
    /// `si_mem_available()`, the `MemAvailable` of `/proc/meminfo`); never negative.
    pub fn mem_available() -> usize {
        // SAFETY: sums atomic counters and watermarks; no lock required.
        let pages = unsafe { bindings::si_mem_available() };
        usize::try_from(pages).unwrap_or(0)
    }

    /// The pages of all swap areas (C `si_swapinfo()` `totalswap`), including one being
    /// switched off. Takes `swap_lock`, so not in interrupt context.
    pub fn swap_total() -> usize {
        let mut info = core::mem::MaybeUninit::<bindings::sysinfo>::zeroed();
        // SAFETY: si_swapinfo writes its fields into the caller's buffer; zeroed is a valid
        // sysinfo.
        let info = unsafe {
            bindings::si_swapinfo(info.as_mut_ptr());
            info.assume_init()
        };
        info.totalswap as usize
    }
}

/// Read-only queries used by mi_async_reclaim and mi_rmap_efficiency.
pub mod folio {
    use crate::bindings;

    /// Number of base pages in this folio.
    ///
    /// # Safety
    ///
    /// Caller holds a reference to this non-null folio, or a lock preventing freeing/splitting
    /// it, for the duration of this call. A reference alone permits an approximate snapshot.
    pub unsafe fn nr_pages(folio: *mut bindings::folio) -> usize {
        // SAFETY: the caller guarantees a live folio protected against freeing.
        unsafe { bindings::shim_folio_nr_pages(folio) }
    }

    /// Number of mappings, sampled with the C folio API.
    ///
    /// # Safety
    ///
    /// Caller holds a reference to this non-null folio or a lock preventing freeing/splitting
    /// it. A concurrent mapping change can make the returned count stale immediately.
    pub unsafe fn mapcount(folio: *mut bindings::folio) -> i32 {
        // SAFETY: the caller guarantees a live folio protected against freeing.
        unsafe { bindings::shim_folio_mapcount(folio) }
    }
}

// Keep new items after the original ones: the order of impl blocks participates in Rust export
// names.
/// An open file (`struct file`), borrowed while its caller keeps it open.
#[repr(transparent)]
pub struct File(Opaque<bindings::file>);

impl File {
    /// Borrows the file at `ptr`.
    ///
    /// # Safety
    /// `ptr` points to a file that stays open for `'a`, for example one that `iterate_fd` passes
    /// to its callback under the file table lock.
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::file) -> &'a Self {
        // SAFETY: Self is a transparent wrapper of Opaque; the caller keeps the file open for 'a.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The number of references to the file (C `file_count()`): a snapshot that may be stale at
    /// once, as in C.
    ///
    /// ```ignore
    /// // C: refs = file_count(file);
    /// let refs = file.count();
    /// ```
    pub fn count(&self) -> usize {
        // SAFETY: the borrow keeps the file open; file_count only reads its reference count.
        unsafe { bindings::file_count(self.0.get()) }
    }
}

/// Tells kmemleak that the allocation at `ptr` is not a leak (C `kmemleak_not_leak()`); nothing
/// without `CONFIG_DEBUG_KMEMLEAK`.
///
/// ```ignore
/// // C: kmemleak_not_leak(header);
/// lunar::mm::kmemleak_not_leak(header.cast());
/// ```
pub fn kmemleak_not_leak(ptr: *const crate::ffi::c_void) {
    // SAFETY: kmemleak only looks the address up in its object tree; it never dereferences an
    // address that it does not track.
    unsafe { bindings::not_leak(ptr) };
}

/// A folio (`struct folio`), borrowed while its caller holds a reference to it.
///
/// ```ignore
/// // C: nr = folio_nr_pages(folio);
/// let nr = folio.nr_pages();
/// ```
#[repr(transparent)]
pub struct Folio(Opaque<bindings::folio>);

impl Folio {
    /// Borrows the folio at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and stays referenced (not freed or split) for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::folio) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the folio for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The number of base pages in the folio (C `folio_nr_pages()`).
    pub fn nr_pages(&self) -> usize {
        // SAFETY: the borrow keeps a reference, so the folio is neither freed nor split.
        unsafe { bindings::shim_folio_nr_pages(self.0.get()) }
    }

    /// Whether the folio is a hugetlbfs folio (C `folio_test_hugetlb()`).
    pub fn is_hugetlb(&self) -> bool {
        // SAFETY: the borrow keeps a reference; the test reads the folio's page type.
        unsafe { bindings::folio_hugetlb(self.0.get()) }
    }
}

/// A page (`struct page`) that a hook borrows from its caller, which keeps it allocated; the
/// owned page of lunar is [`Page`].
#[repr(transparent)]
pub struct BorrowedPage(Opaque<bindings::page>);

impl BorrowedPage {
    /// Borrows the page at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and stays allocated for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::page) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the page for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The page's address, for comparison and for the feature's own FFI.
    pub fn as_ptr(&self) -> *mut bindings::page {
        self.0.get()
    }
}

/// A page cache mapping (`struct address_space`), borrowed while its inode is live.
#[repr(transparent)]
pub struct AddressSpace(Opaque<bindings::address_space>);

impl AddressSpace {
    /// Borrows the mapping at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and its inode stays live for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::address_space) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the mapping for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The mapping's address, for comparison and for the feature's own FFI.
    pub fn as_ptr(&self) -> *mut bindings::address_space {
        self.0.get()
    }
}

/// A memory node (`pg_data_t`). Nodes are never freed on GKI (no memory hot-remove of a
/// whole node), so a borrow from a hook stays valid for the call.
///
/// ```ignore
/// // C: nid = pgdat->node_id;
/// // C: file = node_page_state_pages(pgdat, NR_ACTIVE_FILE) +
/// // C:        node_page_state_pages(pgdat, NR_INACTIVE_FILE);
/// let nid = pgdat.id();
/// let file = pgdat.file_pages();
/// ```
#[repr(transparent)]
pub struct PgData(Opaque<bindings::pglist_data>);

impl PgData {
    /// Borrows the node at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is a non-NULL, online node for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::pglist_data) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the node for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The node id (C `pgdat->node_id`).
    pub fn id(&self) -> i32 {
        // SAFETY: the node is live; node_id never changes after boot.
        unsafe { bindings::node_id(self.0.get()) }
    }

    /// File pages on the node's LRUs: `NR_ACTIVE_FILE` plus `NR_INACTIVE_FILE`, a snapshot of
    /// the node counters (C `node_page_state_pages()`).
    pub fn file_pages(&self) -> usize {
        // SAFETY: the node is live; the counters are read with atomics.
        unsafe { bindings::node_file_pages(self.0.get()) }
    }

    pub(crate) fn as_ptr(&self) -> *mut bindings::pglist_data {
        self.0.get()
    }
}

/// Which LRU lists one reclaim pass scans, as `get_scan_count()` chose it.
///
/// ```ignore
/// // C: if (*scan == SCAN_FRACT) *scan = SCAN_ANON;
/// if scan.get() == Scan::Fract {
///     scan.set(Scan::Anon);
/// }
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scan {
    /// `SCAN_EQUAL`: both lists, in proportion to their size.
    Equal,
    /// `SCAN_FRACT`: both lists, by the anon/file fractions that C computed.
    Fract,
    /// `SCAN_ANON`: anonymous pages only.
    Anon,
    /// `SCAN_FILE`: file pages only.
    File,
}

/// The `enum scan_balance` of one `get_scan_count()` call, borrowed by its hook.
///
/// The enum is private to `mm/vmscan.c` (r73 :2445, r75 :2479); the values are copied from
/// there. The kCFI encoding names the C enum, so a probe that takes `*mut ScanBalance` has the
/// type of the C caller.
#[repr(transparent)]
#[cfi_encoding = "12scan_balance"]
pub struct ScanBalance(u32);

impl ScanBalance {
    const EQUAL: u32 = 0;
    const FRACT: u32 = 1;
    const ANON: u32 = 2;
    const FILE: u32 = 3;

    /// Borrows the value at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is the caller's initialized `scan_balance`, exclusive for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut ScanBalance) -> &'a mut Self {
        // SAFETY: the caller guarantees an initialized, exclusive value for 'a.
        unsafe { &mut *ptr }
    }

    /// What this pass scans.
    pub fn get(&self) -> Scan {
        match self.0 {
            Self::EQUAL => Scan::Equal,
            Self::FRACT => Scan::Fract,
            Self::ANON => Scan::Anon,
            _ => Scan::File,
        }
    }

    /// Changes what this pass scans.
    ///
    /// `Scan::Fract` keeps the current value unless it is already `Fract`: C computes the
    /// fractions only on its way to `SCAN_FRACT`, so another pass has none to use.
    pub fn set(&mut self, scan: Scan) {
        self.0 = match scan {
            Scan::Equal => Self::EQUAL,
            Scan::Fract => return,
            Scan::Anon => Self::ANON,
            Scan::File => Self::FILE,
        };
    }
}

/// The nodes that have memory (C `for_each_node_state(nid, N_MEMORY)`), each borrowed for good:
/// node data is never freed.
///
/// ```ignore
/// // C: for_each_node_state(nid, N_MEMORY) { pgdat = NODE_DATA(nid); ... }
/// for node in lunar::mm::memory_nodes() { ... }
/// ```
pub fn memory_nodes() -> MemoryNodes {
    MemoryNodes(-1)
}

/// See [`memory_nodes`].
pub struct MemoryNodes(i32);

impl Iterator for MemoryNodes {
    type Item = &'static PgData;

    fn next(&mut self) -> Option<&'static PgData> {
        if self.0 == i32::MAX {
            return None;
        }
        // SAFETY: reads the node state mask; any context.
        let nid = unsafe { bindings::node_next_memory(self.0) };
        if nid < 0 {
            self.0 = i32::MAX;
            return None;
        }
        self.0 = nid;
        // SAFETY: a node with memory has node data, which is never freed.
        Some(unsafe { PgData::from_raw(bindings::node_data(nid)) })
    }
}

/// The `vm.swappiness` maximum (C `MAX_SWAPPINESS`): reclaim weighs anonymous pages as high as
/// it can.
pub const MAX_SWAPPINESS: u32 = bindings::MAX_SWAPPINESS;

/// Whether the multi-gen LRU is on (C `lru_gen_enabled()`): its `enabled` sysfs file selects the
/// LRU that reclaim uses, so this can change at any time. False without `CONFIG_LRU_GEN`.
pub fn lru_gen_enabled() -> bool {
    // SAFETY: reads a static key; any context.
    unsafe { bindings::lru_gen_on() }
}

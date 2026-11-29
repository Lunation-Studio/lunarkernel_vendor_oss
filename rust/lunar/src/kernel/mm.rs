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

    /// Reads the filesystem magic, checking each pointer as the original C accessor did.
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

    /// Performs the original three C stores in start/size/async_size order, without new locks.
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
    task: &kernel::task::Task,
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

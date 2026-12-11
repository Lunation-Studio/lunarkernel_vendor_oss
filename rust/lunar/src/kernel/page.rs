// SPDX-License-Identifier: GPL-2.0

//! [`Page`]: an owned page for block I/O and encryption, and [`noio`] for the allocations
//! of a block I/O path (android16-6.12, `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`).

use crate::{
    bindings,
    prelude::*, //
};
use core::ptr::NonNull;
use kernel::page::PAGE_SIZE;

// The most pages that Page::alloc_into() asks the bulk allocator for at once.
const BULK: usize = 16;

/// One zeroed page allocated with `GFP_NOIO`, freed on drop (C
/// `alloc_page(GFP_NOIO | __GFP_ZERO)`, `__free_page()`). `GFP_NOIO` never starts I/O to reclaim
/// memory, so the page can be allocated on swap and writeback paths; the zeroing keeps old
/// kernel memory out of the parts of a page that a bio writes but the caller never filled.
///
/// The contents are copied in and out (C `memcpy_to_page()`, `memcpy_from_page()`), never
/// borrowed: a bio or a cipher may write them while the page is shared, as in C, which is a
/// data race on the contents but not on any Rust value.
///
/// ```ignore
/// // C: page = alloc_page(GFP_NOIO | __GFP_ZERO);
/// //    memcpy_to_page(page, 0, obj, len);
/// let page = Page::alloc()?;
/// page.write(0, obj)?;
/// ```
pub struct Page(NonNull<bindings::page>);

// SAFETY: the page is a kernel allocation without task affinity, freed by whichever task drops
// the owner.
unsafe impl Send for Page {}

// SAFETY: shared access only copies the contents through C, which is no Rust data race.
unsafe impl Sync for Page {}

impl Page {
    /// Allocates a zeroed page; `ENOMEM` when out of memory. May sleep.
    pub fn alloc() -> Result<Self> {
        // SAFETY: GFP_NOIO allocation of one page, owned by the result.
        NonNull::new(unsafe { bindings::page_alloc() })
            .map(Self)
            .ok_or(ENOMEM)
    }

    /// Appends zeroed pages to `pages` until it holds `nr`, taken from the bulk allocator
    /// (C `alloc_pages_bulk_array(GFP_NOIO | __GFP_ZERO)`); `ENOMEM` when out of memory, with
    /// the pages allocated so far left in `pages`. Allocates nothing for the vector when it
    /// has room for `nr` pages; otherwise it grows the vector with `GFP_KERNEL`, so on an I/O
    /// path call it inside [`noio`] or with room reserved. May sleep.
    pub fn alloc_into(pages: &mut KVec<Self>, nr: usize) -> Result {
        while pages.len() < nr {
            let before = pages.len();
            let want = (nr - before).min(BULK);
            pages.reserve(want, GFP_KERNEL)?;
            let mut raw = [core::ptr::null_mut(); BULK];
            // SAFETY: the helper fills NULL entries among the first `want` of `raw`, all
            // in bounds, with GFP_NOIO pages that the result owns.
            unsafe { bindings::page_alloc_bulk(raw.as_mut_ptr(), want as _) };
            for page in raw.into_iter().filter_map(NonNull::new) {
                // There is room for `want` pages, as many as the helper fills; a page that
                // did not fit would be freed.
                let _ = pages.push_within_capacity(Self(page));
            }
            if pages.len() == before {
                return Err(ENOMEM);
            }
        }
        Ok(())
    }

    /// Copies `out.len()` bytes from `offset` of the page into `out`; `EINVAL` past the end
    /// of the page.
    #[inline]
    pub fn read(&self, offset: usize, out: &mut [u8]) -> Result {
        check(offset, out.len())?;
        // SAFETY: the range is inside the page and out is writable for its length.
        unsafe { bindings::page_read(self.0.as_ptr(), offset, out.as_mut_ptr().cast(), out.len()) };
        Ok(())
    }

    /// Copies `data` to `offset` of the page; `EINVAL` past the end of the page.
    #[inline]
    pub fn write(&self, offset: usize, data: &[u8]) -> Result {
        check(offset, data.len())?;
        // SAFETY: the range is inside the page and data is readable for its length.
        unsafe { bindings::page_write(self.0.as_ptr(), offset, data.as_ptr().cast(), data.len()) };
        Ok(())
    }

    /// Zeroes `len` bytes from `offset` of the page; `EINVAL` past the end of the page.
    #[inline]
    pub fn zero(&self, offset: usize, len: usize) -> Result {
        check(offset, len)?;
        // SAFETY: the range is inside the page.
        unsafe { bindings::page_zero(self.0.as_ptr(), offset, len) };
        Ok(())
    }

    /// The C page, for the block and crypto wrappers of lunar.
    pub(crate) fn as_ptr(&self) -> *mut bindings::page {
        self.0.as_ptr()
    }
}

#[inline]
fn check(offset: usize, len: usize) -> Result {
    if offset > PAGE_SIZE || len > PAGE_SIZE - offset {
        return Err(EINVAL);
    }
    Ok(())
}

impl Drop for Page {
    fn drop(&mut self) {
        // SAFETY: the page is ours; no bio or cipher holds it once its owner is dropped.
        unsafe { bindings::page_free(self.0.as_ptr()) };
    }
}

/// Runs `run` with every allocation of the task in it made as with `GFP_NOIO` (C
/// `memalloc_noio_save()` and `memalloc_noio_restore()`): reclaim that an allocation enters
/// starts no I/O, so a block I/O path, or code inside the submission of a bio, can allocate
/// with `GFP_KERNEL` (the allocation flags of Rust have no `GFP_NOIO`) without waiting for I/O
/// that waits for it. Nests; the old state comes back when `run` returns.
///
/// ```ignore
/// // C: flags = memalloc_noio_save();
/// //    io = kzalloc(sizeof(*io), GFP_KERNEL);
/// //    memalloc_noio_restore(flags);
/// let io = lunar::mm::noio(|| KBox::new(Io::new(), GFP_KERNEL))?;
/// ```
pub fn noio<R>(run: impl FnOnce() -> R) -> R {
    let noio = bindings::PF_MEMALLOC_NOIO;
    // SAFETY: only the task itself changes its own flags outside fork and exit, as in C.
    let old = unsafe {
        let task = bindings::get_current();
        let old = (*task).flags & noio;
        (*task).flags |= noio;
        old
    };
    let result = run();
    // SAFETY: as above; restores the bit that this call found.
    unsafe {
        let task = bindings::get_current();
        (*task).flags = ((*task).flags & !noio) | old;
    }
    result
}

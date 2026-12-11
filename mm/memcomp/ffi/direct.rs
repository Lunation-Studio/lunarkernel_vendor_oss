// SPDX-License-Identifier: GPL-2.0-only

//! The direct swap paths: zram0's synchronous swap reads and its swap writes served by the
//! engine without a bio.
//!
//! The swap core calls the read hook (`android_rvh_swap_read_folio_bdev_sync`) and the write
//! hook (`lunar_rvh_swap_write_direct`, from core/hooks) for every synchronous swap device. A
//! call for another device, while no engine serves zram0, or that another probe of the hook has
//! already taken, leaves the outputs alone, and the core goes on as before. The check reads the
//! published engine inside an RCU read section, as reset frees an engine only a grace period
//! after it unpublished it. Once the device is the engine's, it is open as swap for the whole
//! call: a swap-in holds the swap device, and swapoff waits for the writeback of every folio in
//! the swap cache, which covers the write call. The host resets only a device that nobody has
//! open, so the engine stays and the stores and loads, which sleep, run outside the RCU
//! section.
//!
//! Neither path goes through the block layer, so zram0's diskstats, the blkcg I/O accounting,
//! `swap_bio_charge` and what `submit_bio()` counts (vmstat `pgpgin`/`pgpgout`, the task's read
//! bytes) do not see these I/Os. The engine's counters do, and so do the host's failed reads
//! and writes.

use core::marker::PhantomData;
use core::ptr::NonNull;

use lunar::bindings::sector_t;
use lunar::block::BlockDevice;
use lunar::mm::{
    BorrowedPage,
    Folio, //
};
use lunar::prelude::*;
use lunar::sync::rcu;
use lunar::vendor_hook::register_restricted;

use crate::direct::Place;

use super::engine::{
    page_memcg,
    Page, //
};
use super::generated::{
    folio,
    memcomp_flush_page,
    memcomp_folio_page,
    memcomp_folio_pages,
    memcomp_page_folio,
    memcomp_read_end,
    memcomp_start_sect,
    zram,
    zram_of_bdev,
    zram_read_failed,
    zram_write_failed, //
};
use super::{
    errno,
    published,
    source,
    Zram0,
    PAGE, //
};

/// Where a swap I/O goes: the engine, its device and the first slot, for as long as the swap
/// core holds the device open (`'a`, the hook call).
struct Target<'a> {
    engine: &'a Zram0,
    zram: NonNull<zram>,
    first: usize,
    /// The I/O's sector relative to its block device, for messages.
    sector: sector_t,
}

impl<'a> Target<'a> {
    /// The target of an I/O at disk sector `sector` of `bdev`, if the engine serves `bdev`.
    fn of(bdev: &'a BlockDevice, sector: sector_t) -> Option<Target<'a>> {
        // SAFETY: the swap core keeps bdev open for the call.
        let zram = NonNull::new(unsafe { zram_of_bdev(bdev.as_ptr().cast()) })?;
        let engine = {
            let _rcu = rcu::read_lock();
            published().filter(|engine| engine.env().is(zram.as_ptr()))?
        };
        // SAFETY: as above.
        let start = unsafe { memcomp_start_sect(bdev.as_ptr().cast()) };
        let place = Place::of(sector, start, PAGE)?;
        Some(Target {
            engine,
            zram,
            first: place.first,
            sector: place.sector,
        })
    }
}

/// The folio of a swap I/O, which the swap core holds for the call (`'a`), and its number of
/// pages.
struct SwapFolio<'a> {
    folio: NonNull<folio>,
    len: usize,
    _call: PhantomData<&'a Folio>,
}

impl<'a> SwapFolio<'a> {
    /// The folio of a swap I/O, which the swap core holds for the call, locked or under
    /// writeback.
    fn of(folio: &'a Folio) -> SwapFolio<'a> {
        let folio = NonNull::from(folio).cast::<folio>();
        // SAFETY: the swap core holds the folio for the call, locked or under writeback, so it
        // is not split.
        let len = unsafe { memcomp_folio_pages(folio.as_ptr()) as usize };
        SwapFolio {
            folio,
            len,
            _call: PhantomData,
        }
    }

    /// The folio of the page of a swap read.
    fn of_page(page: &'a BorrowedPage) -> SwapFolio<'a> {
        // SAFETY: the swap core holds the folio of the page for the call, and page_folio() of a
        // page is never NULL.
        SwapFolio::of(unsafe { Folio::from_raw(memcomp_page_folio(page.as_ptr().cast()).cast()) })
    }

    /// The page at `i`, if the folio has one there.
    fn page(&self, i: usize) -> Option<&Page> {
        if i >= self.len {
            return None;
        }
        // SAFETY: as in of(); i is a page of the folio, and folio_page() of a page of the folio
        // is never NULL.
        Some(unsafe {
            Page::from_raw(NonNull::new_unchecked(memcomp_folio_page(
                self.folio.as_ptr(),
                i as _,
            )))
        })
    }

    fn pages(&self) -> Pages<'_, 'a> {
        Pages {
            folio: self,
            next: 0,
        }
    }
}

/// The pages of a [`SwapFolio`], in order.
struct Pages<'f, 'a> {
    folio: &'f SwapFolio<'a>,
    next: usize,
}

impl<'f> Iterator for Pages<'f, '_> {
    type Item = &'f Page;

    fn next(&mut self) -> Option<&'f Page> {
        let page = self.folio.page(self.next)?;
        self.next += 1;
        Some(page)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.folio.len - self.next;
        (left, Some(left))
    }
}

impl ExactSizeIterator for Pages<'_, '_> {}

/// Stores a folio that the swap core writes to zram0, in place of its bio, unless another probe
/// of the hook took the write.
#[lunar::hook(lunar_rvh_swap_write_direct)]
pub(crate) fn swap_write_direct(
    _data: &(),
    bdev: &BlockDevice,
    sector: sector_t,
    folio: &Folio,
    err: &mut c_int,
    handled: &mut bool,
) {
    if *handled {
        return;
    }
    let Some(target) = Target::of(bdev, sector) else {
        return;
    };
    let folio = SwapFolio::of(folio);
    let memcg = folio.page(0).and_then(page_memcg);
    let stored = target
        .engine
        .store_folio(target.first, folio.pages(), memcg.as_ref(), source());
    *err = match stored {
        Ok(()) => 0,
        Err(error) => {
            // SAFETY: the device is open (module documentation).
            unsafe { zram_write_failed(target.zram.as_ptr()) };
            errno(error)
        }
    };
    *handled = true;
}

/// Reads a folio that the swap core reads from zram0 synchronously, in place of its bio, unless
/// another probe of the hook took the read: the hook then ends the read, as the bio's completion
/// would.
#[lunar::hook(android_rvh_swap_read_folio_bdev_sync)]
pub(crate) fn swap_read_folio_bdev_sync(
    _data: &(),
    bdev: &BlockDevice,
    sector: sector_t,
    page: &BorrowedPage,
    read: &mut bool,
) {
    if *read {
        return;
    }
    let Some(target) = Target::of(bdev, sector) else {
        return;
    };
    // Nothing is counted before this point, so the bio path counts nothing twice.
    *read = true;
    let folio = SwapFolio::of_page(page);
    let mut ok = true;
    for (i, page) in folio.pages().enumerate() {
        if target.engine.load(target.first + i, page).is_err() {
            ok = false;
            break;
        }
        // SAFETY: a page of the locked folio, filled above.
        unsafe { memcomp_flush_page(page.as_ptr()) };
    }
    if !ok {
        // SAFETY: the device is open (module documentation).
        unsafe { zram_read_failed(target.zram.as_ptr()) };
    }
    // SAFETY: the folio is locked and this hook took its read over; ending it unlocks it once.
    unsafe {
        memcomp_read_end(
            folio.folio.as_ptr(),
            ok,
            bdev.as_ptr().cast(),
            target.sector,
        )
    };
}

/// Attaches both hooks for good, as the last step of module init (which returns `Ok` after
/// it). A hook that cannot be attached leaves its I/O on the bio path.
pub(crate) fn attach() {
    // SAFETY: memcomp is built in, so the probe code and its static data stay even if init
    // failed later; it does not (the caller's promise).
    let reads = unsafe { register_restricted::<swap_read_folio_bdev_sync::Hook>(&()) };
    match reads {
        Ok(_) => pr_info!("zram0 swap reads skip the block layer\n"),
        Err(error) => pr_warn!("zram0 swap reads stay on bios: {:?}\n", error),
    }
    // SAFETY: as above.
    let writes = unsafe { register_restricted::<swap_write_direct::Hook>(&()) };
    match writes {
        Ok(_) => pr_info!("zram0 swap writes skip the block layer\n"),
        Err(error) => pr_warn!("zram0 swap writes stay on bios: {:?}\n", error),
    }
}

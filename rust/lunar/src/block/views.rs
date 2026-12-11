// SPDX-License-Identifier: GPL-2.0

//! Thin views that do not borrow a C object's entire storage.

use crate::bindings;
use core::{
    marker::PhantomData,
    ptr::{
        addr_of,
        addr_of_mut, //
    }, //
};

mod trace;

pub use trace::DataOp;

macro_rules! view {
    ($(#[$doc:meta])* $name:ident, $raw:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy)]
        #[repr(transparent)]
        pub struct $name<'a>(*mut bindings::$raw, PhantomData<&'a ()>);

        impl<'a> $name<'a> {
            /// Borrows a raw callback argument without taking a reference or adding a pin.
            ///
            /// # Safety
            /// The pointer is non-null, aligned and live for `'a`. The fields read through
            /// the view must be initialized and stable or protected by the caller for `'a`.
            #[inline]
            pub unsafe fn from_raw(raw: *mut bindings::$raw) -> Self {
                Self(raw, PhantomData)
            }

            /// Returns the borrowed C address, without transferring ownership.
            #[inline]
            pub fn as_ptr(self) -> *mut bindings::$raw {
                self.0
            }
        }
    };
}

view!(
    /// A request queue retained by the block core during a callback.
    Queue,
    request_queue
);

view!(
    /// A hardware dispatch context retained by its queue.
    HardwareContext,
    blk_mq_hw_ctx
);

view!(
    /// A live request borrowed in its current block-core phase.
    Request,
    request
);

view!(
    /// A bio retained by its caller or attached to a live request.
    Bio,
    bio
);

view!(
    /// The block allocator's live input/output descriptor.
    AllocData,
    blk_mq_alloc_data
);

impl Queue<'_> {
    /// Returns the allocation NUMA node, fixed for the lifetime of the queue.
    #[inline]
    pub fn node(self) -> i32 {
        // SAFETY: the view retains the queue and the node is immutable.
        unsafe { (*self.0).node }
    }

    /// Takes a snapshot of the queue's scheduler request depth.
    #[inline]
    pub fn depth(self) -> u32 {
        // SAFETY: depth can be updated by the core; this is the READ_ONCE snapshot.
        unsafe { addr_of!((*self.0).nr_requests).read_volatile() as u32 }
    }

    /// Returns the queue's disk address, possibly null, without taking a reference.
    #[inline]
    pub fn disk(self) -> *mut bindings::gendisk {
        // SAFETY: the queue owns this association through the scheduler callbacks.
        unsafe { (*self.0).disk }
    }
}

impl<'a> HardwareContext<'a> {
    /// Borrows the queue that retains this hardware context.
    #[inline]
    pub fn queue(self) -> Queue<'a> {
        // SAFETY: the hardware context's queue is initialized and outlives the context.
        unsafe { Queue::from_raw((*self.0).queue) }
    }

    /// Sets the scheduler tag bitmap's minimum shallow depth during setup or a depth change.
    ///
    /// # Safety
    /// The core has installed scheduler tags and excluded their reallocation and users.
    #[inline]
    pub unsafe fn set_min_shallow_depth(self, depth: u32) {
        // SAFETY: the caller guarantees the bitmap is initialized and quiesced.
        unsafe {
            let tags = (*self.0).sched_tags;
            bindings::sbitmap_queue_min_shallow_depth(addr_of_mut!((*tags).bitmap_tags), depth);
        }
    }
}

impl<'a> Request<'a> {
    /// Returns the request's native operation and command flags.
    #[inline]
    pub fn opf(self) -> u32 {
        // SAFETY: the request's live callback phase retains its command flags.
        unsafe { (*self.0).cmd_flags }
    }

    /// Takes a snapshot of the request flags.
    #[inline]
    pub fn flags(self) -> u32 {
        // SAFETY: the callback retains the request; READ_ONCE avoids inventing repeated loads.
        unsafe { addr_of!((*self.0).rq_flags).read_volatile() }
    }

    /// Returns the request start sector.
    #[inline]
    pub fn sector(self) -> u64 {
        // SAFETY: the view's phase retains the current sector, including during merge callbacks.
        unsafe { (*self.0).__sector }
    }

    /// Borrows the attached first bio, if the request has one.
    #[inline]
    pub fn bio(self) -> Option<Bio<'a>> {
        // SAFETY: the request owns this bio until the callback has finished using it.
        let bio = unsafe { addr_of!((*self.0).bio).read_volatile() };
        if bio.is_null() {
            None
        } else {
            // SAFETY: the non-null bio is retained by the borrowed request.
            Some(unsafe { Bio::from_raw(bio) })
        }
    }

    /// Borrows the queue that retains this request.
    #[inline]
    pub fn queue(self) -> Queue<'a> {
        // SAFETY: the request's queue-use reference keeps this queue live.
        unsafe { Queue::from_raw((*self.0).q) }
    }
}

impl Bio<'_> {
    /// Returns the bio's native operation and command flags.
    #[inline]
    pub fn opf(self) -> u32 {
        // SAFETY: the view retains a submitted bio with initialized flags.
        unsafe { (*self.0).bi_opf }
    }

    /// Returns the bio's encoded I/O priority.
    #[inline]
    pub fn ioprio(self) -> u16 {
        // SAFETY: the bio is pinned and the caller owns or serializes it at this stage.
        unsafe { (*self.0).bi_ioprio }
    }

    /// Returns the end sector, using the same arithmetic as `bio_end_sector`.
    #[inline]
    pub fn end_sector(self) -> u64 {
        // SAFETY: the core has initialized the bio iterator and excludes mutation here.
        unsafe {
            (*self.0)
                .bi_iter
                .bi_sector
                .wrapping_add(((*self.0).bi_iter.bi_size >> 9).into())
        }
    }
}

impl<'a> AllocData<'a> {
    /// Borrows the queue for which the core is allocating a request.
    #[inline]
    pub fn queue(self) -> Queue<'a> {
        // SAFETY: the allocator retains this queue across limit_depth.
        unsafe { Queue::from_raw((*self.0).q) }
    }

    /// Writes the allocator's shallow depth, including zero for no limit.
    #[inline]
    pub fn set_shallow_depth(self, depth: u32) {
        // SAFETY: limit_depth owns the allocator's stack descriptor until return.
        unsafe { addr_of_mut!((*self.0).shallow_depth).write(depth) };
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Request<'_> {
    /// Whether the block core may merge bios into the request (C `rq_mergeable()`).
    #[inline]
    pub fn mergeable(self) -> bool {
        // SAFETY: the view's phase retains the request; rq_mergeable only reads its flags.
        unsafe { bindings::block_rq_mergeable(self.0) }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! What the block trace events read from a bio and a request: their data operation, device,
//! size, start time and address.

use super::{
    Bio,
    Request, //
};
use crate::bindings;
use core::ptr::addr_of;

/// The data operation of a bio or a request: C `bio_op()` or `req_op()` when it is
/// `REQ_OP_READ` or `REQ_OP_WRITE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataOp {
    /// `REQ_OP_READ`.
    Read,
    /// `REQ_OP_WRITE`.
    Write,
}

impl DataOp {
    fn from_opf(opf: u32) -> Option<Self> {
        match opf & ((1 << bindings::REQ_OP_BITS) - 1) {
            bindings::req_op_REQ_OP_READ => Some(Self::Read),
            bindings::req_op_REQ_OP_WRITE => Some(Self::Write),
            _ => None,
        }
    }
}

impl Bio<'_> {
    /// The bio's data operation (C `bio_op()`); `None` for any other operation.
    #[inline]
    pub fn data_op(self) -> Option<DataOp> {
        DataOp::from_opf(self.opf())
    }

    /// The device number of the bio's disk (C `bio_dev()`); `None` for a bio without a block
    /// device.
    #[inline]
    pub fn dev(self) -> Option<u32> {
        // SAFETY: the view keeps the bio live; a bio's block device and the disk it belongs to
        // stay live while the bio is in flight, and the disk's numbers never change.
        unsafe {
            let bdev = addr_of!((*self.0).bi_bdev).read();
            if bdev.is_null() {
                return None;
            }
            let disk = (*bdev).bd_disk;
            Some(((*disk).major as u32) << bindings::MINORBITS | (*disk).first_minor as u32)
        }
    }

    /// The bytes that the bio has left to transfer (`bio->bi_iter.bi_size`).
    #[inline]
    pub fn size(self) -> u32 {
        // SAFETY: the view keeps the bio live; the iterator is initialized before submission.
        unsafe { (*self.0).bi_iter.bi_size }
    }

    /// The bio's address, as a key that is never followed.
    #[inline]
    pub fn key(self) -> usize {
        self.0 as usize
    }
}

impl Request<'_> {
    /// The request's data operation (C `req_op()`); `None` for any other operation.
    #[inline]
    pub fn data_op(self) -> Option<DataOp> {
        DataOp::from_opf(self.opf())
    }

    /// The bytes that the request has left to transfer (C `blk_rq_bytes()`).
    #[inline]
    pub fn bytes(self) -> u32 {
        // SAFETY: the view's phase retains the request and its current length.
        unsafe { (*self.0).__data_len }
    }

    /// When the request was allocated or started (`rq->start_time_ns`, monotonic nanoseconds).
    #[inline]
    pub fn start_ns(self) -> u64 {
        // SAFETY: the view's phase retains the request; the block core sets the time before
        // the request reaches a trace event.
        unsafe { (*self.0).start_time_ns }
    }

    /// The request's address, as a key that is never followed.
    #[inline]
    pub fn key(self) -> usize {
        self.0 as usize
    }
}

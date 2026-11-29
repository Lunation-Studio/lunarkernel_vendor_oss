// SPDX-License-Identifier: GPL-2.0

//! Owned, zero-initialized memory from the kernel DMA allocation zone.

use crate::{
    bindings,
    prelude::*, //
};
use core::{
    mem,
    ops::Range,
    ptr::NonNull,
    slice, //
};

/// Allocation suitable for `dma_map_single`. This does not map memory for any device.
pub struct DmaBuffer {
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: the allocation is owned and its release is independent of the allocating task.
unsafe impl Send for DmaBuffer {}

// SAFETY: shared access is read-only, including for DMA transmit. Receive is exclusive.
unsafe impl Sync for DmaBuffer {}

impl DmaBuffer {
    /// Allocates and clears a physically contiguous buffer in process context.
    pub fn zeroed(len: usize) -> Result<Self> {
        if len > isize::MAX as usize {
            return Err(EINVAL);
        }
        let ptr = if len == 0 {
            NonNull::dangling()
        } else {
            // SAFETY: the returned memory is either null or uniquely owned for `len` bytes.
            NonNull::new(unsafe { bindings::lunar_rust_helper_kzalloc_dma(len) }.cast())
                .ok_or(ENOMEM)?
        };
        Ok(Self { ptr, len })
    }

    /// Borrows the initialized bytes.
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: allocation is live and zeroed. A zero length permits the dangling pointer.
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// Exclusively borrows the initialized bytes.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: allocation is live and this borrow is exclusive.
        unsafe { slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// Borrows a range as a DMA transmit source.
    pub fn tx(&self, range: Range<usize>) -> Result<Tx<'_>> {
        Ok(Tx(self.as_slice().get(range).ok_or(EINVAL)?))
    }

    /// Exclusively borrows a range as a DMA receive destination.
    pub fn rx(&mut self, range: Range<usize>) -> Result<Rx<'_>> {
        Ok(Rx(self.as_mut_slice().get_mut(range).ok_or(EINVAL)?))
    }
}

impl Drop for DmaBuffer {
    fn drop(&mut self) {
        if self.len != 0 {
            // SAFETY: this owns the original kmalloc pointer and drops it once.
            unsafe { bindings::kfree(self.ptr.as_ptr().cast()) };
        }
    }
}

/// Immutable DMA transmit buffer borrow.
pub struct Tx<'a>(pub(crate) &'a [u8]);

/// Exclusive DMA receive buffer borrow.
pub struct Rx<'a>(pub(crate) &'a mut [u8]);

/// Places a value in DMA-zone kmalloc memory. The value itself is ordinary Rust data.
pub fn boxed<T>(value: T) -> Result<KBox<T>> {
    if mem::size_of::<T>() == 0 {
        return Ok(KBox::new(value, GFP_KERNEL)?);
    }
    let allocation = DmaBuffer::zeroed(mem::size_of::<T>())?;
    let ptr = allocation.ptr.cast::<T>().as_ptr();
    if !ptr.is_aligned() {
        return Err(ENOMEM);
    }
    mem::forget(allocation);
    // SAFETY: the uniquely owned kmalloc memory has the checked size and alignment. KBox
    // with its kmalloc allocator drops the initialized value and frees it with kfree.
    Ok(unsafe {
        ptr.write(value);
        KBox::from_raw(ptr)
    })
}

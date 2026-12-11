// SPDX-License-Identifier: GPL-2.0

//! A block device borrowed for one hook call.

use crate::bindings;
use kernel::types::Opaque;

/// A block device (`struct block_device`), borrowed while its caller holds it open.
///
/// ```ignore
/// // C: if (bdev->bd_dev == zram_dev) { ... }
/// if bdev.dev() == zram_dev { ... }
/// ```
#[repr(transparent)]
pub struct BlockDevice(Opaque<bindings::block_device>);

impl BlockDevice {
    /// Borrows the device at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and stays open for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::block_device) -> &'a Self {
        // SAFETY: Self is a transparent Opaque; the caller keeps the device open for 'a.
        unsafe { &*ptr.cast() }
    }

    /// The device number (C `bdev->bd_dev`), for `MAJOR()`/`MINOR()` style comparisons.
    pub fn dev(&self) -> u32 {
        // SAFETY: an open device's number does not change.
        unsafe { bindings::bdev_dev(self.0.get()) }
    }

    /// The device's address, for comparison and for the feature's own FFI.
    pub fn as_ptr(&self) -> *mut bindings::block_device {
        self.0.get()
    }
}

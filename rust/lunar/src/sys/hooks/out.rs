// SPDX-License-Identifier: GPL-2.0

/// Exclusive, callback-local, write-only storage. The pointee need not be initialized.
/// No reference to an initialized `T` is ever formed, including on an unwritten path.
pub struct Out<'a, T: Copy> {
    pointer: *mut T,
    _borrow: core::marker::PhantomData<&'a mut core::mem::MaybeUninit<T>>,
}

impl<T: Copy> Out<'_, T> {
    /// Borrows output storage without reading its previous contents.
    ///
    /// # Safety
    /// `pointer` must be non-NULL, aligned, writable and exclusively accessible for `'a`.
    /// The caller must only read the output on paths that initialize it.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(pointer: *mut T) -> Out<'a, T> {
        Out {
            pointer,
            _borrow: core::marker::PhantomData,
        }
    }

    /// Initializes the output. This type deliberately has no read operation.
    pub fn set(&self, value: T) {
        // SAFETY: the constructor guarantees exclusive writable storage; write never reads it.
        unsafe { self.pointer.write(value) };
    }
}

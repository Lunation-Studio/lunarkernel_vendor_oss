// SPDX-License-Identifier: GPL-2.0

//! Array module parameters ([`params!`](crate::params!) entries of type `[T; N]`).

use super::Scalar;
use core::marker::PhantomData;

/// A module-local array parameter (C `module_param_array()` with no element count).
///
/// ```ignore
/// lunar::params! {
///     THRESH: [u32; 4] {
///         default: [150, 150, 150, 150],
///         description: "Per-cluster thresholds.",
///     },
/// }
///
/// let limit = THRESH.get(cluster);
/// ```
///
/// The same in C:
///
/// ```c
/// static unsigned int thresh[4] = { 150, 150, 150, 150 };
/// module_param_array(thresh, uint, NULL, 0644);
/// MODULE_PARM_DESC(thresh, "Per-cluster thresholds.");
///
/// unsigned int limit = READ_ONCE(thresh[cluster]);
/// ```
///
/// A write through sysfs sets the elements one by one, so a reader may see some new and some old
/// elements, as in C.
pub struct ParamArray<T: Scalar, const N: usize> {
    ptr: fn() -> *mut T,
    _type: PhantomData<T>,
}

impl<T: Scalar, const N: usize> ParamArray<T, N> {
    /// Creates a view of permanent C array storage, for the declaration macros.
    ///
    /// # Safety
    ///
    /// `ptr()` always returns live, aligned, initialized writable C storage of exactly `N`
    /// elements of `T`. The storage must outlive every use of the returned view (normally the
    /// defining module).
    #[doc(hidden)]
    pub const unsafe fn new(ptr: fn() -> *mut T) -> Self {
        Self {
            ptr,
            _type: PhantomData,
        }
    }

    /// Samples element `index` using READ_ONCE. Panics if `index` is not below `N`.
    pub fn get(&self, index: usize) -> T {
        assert!(index < N);
        // SAFETY: the declaration macro guarantees N live elements of T; index is in bounds.
        unsafe { T::read((self.ptr)().add(index)) }
    }

    /// Stores element `index` using WRITE_ONCE. Panics if `index` is not below `N`.
    pub fn set(&self, index: usize, value: T) {
        assert!(index < N);
        // SAFETY: the declaration macro guarantees N writable elements of T; index is in bounds.
        unsafe { T::write((self.ptr)().add(index), value) };
    }

    /// Samples every element, each with READ_ONCE (not one atomic snapshot).
    pub fn values(&self) -> [T; N] {
        core::array::from_fn(|index| self.get(index))
    }
}

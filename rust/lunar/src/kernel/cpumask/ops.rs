// SPDX-License-Identifier: GPL-2.0

//! Mask operations that the `Cpumask` of both kernel branches lacks.
//!
//! Every operation calls the C function or macro of the same name, so the bound it works to is
//! the C one: `nr_cpu_ids`, or `NR_CPUS` on kernels where `NR_CPUS` fits one word. A CPU number
//! that an operation returns is a [`CpuId`], below `nr_cpu_ids`; where C returns a number at or
//! above `nr_cpu_ids` (an empty result), Rust returns `None`.

use crate::{
    bindings,
    cpumask::{
        CpuId,
        Cpumask, //
    }, //
};

/// Whether the two masks share a CPU (C `cpumask_intersects()`).
///
/// ```ignore
/// // C: if (cpumask_intersects(&cluster->cpus, mask))
/// if lunar::cpumask::intersects(cluster_cpus, mask) {}
/// ```
#[inline]
pub fn intersects(first: &Cpumask, second: &Cpumask) -> bool {
    // SAFETY: both borrows are valid cpumasks for the duration of the call, which only reads them.
    unsafe { bindings::shim_cpumask_intersects(first.as_raw(), second.as_raw()) }
}

/// A CPU number that C returned, or `None` at or above `nr_cpu_ids`.
#[inline]
fn found(cpu: u32) -> Option<CpuId> {
    CpuId::from_u32(cpu)
}

impl Cpumask {
    /// The lowest CPU in the mask (C `cpumask_first()`), `None` when there is none.
    ///
    /// ```ignore
    /// // C: cpu = cpumask_first(&available_cpus);
    /// //    if (cpu < nr_cpu_ids) ...
    /// if let Some(cpu) = available.first() {}
    /// ```
    #[inline]
    pub fn first(&self) -> Option<CpuId> {
        // SAFETY: the borrow is a valid cpumask for the call, which only reads it.
        found(unsafe { bindings::shim_cpumask_first(self.as_raw()) })
    }

    /// The lowest CPU in the mask above `cpu` (C `cpumask_next(cpu, mask)`).
    ///
    /// ```ignore
    /// // C: next = cpumask_next(cpu, mask);
    /// let next = mask.next(cpu);
    /// ```
    #[inline]
    pub fn next(&self, cpu: CpuId) -> Option<CpuId> {
        // SAFETY: the borrow is a valid cpumask for the call; a CpuId is a valid `n`.
        found(unsafe { bindings::shim_cpumask_next(i32::from(cpu), self.as_raw()) })
    }

    /// The next CPU in the mask after `cpu`, starting again from the lowest one past the end
    /// (C `cpumask_next_wrap(cpu, mask)` of 6.18). Returns `cpu` when it is the only CPU in the
    /// mask, and `None` for an empty mask.
    ///
    /// ```ignore
    /// // C: cpu = cpumask_next(cpu, mask);
    /// //    if (cpu >= nr_cpu_ids)
    /// //            cpu = cpumask_first(mask);
    /// let cpu = mask.next_wrap(cpu);
    /// ```
    #[inline]
    pub fn next_wrap(&self, cpu: CpuId) -> Option<CpuId> {
        self.next(cpu).or_else(|| self.first())
    }

    /// The highest CPU in the mask (C `cpumask_last()`), `None` when there is none.
    ///
    /// ```ignore
    /// // C: cpu = cpumask_last(&cluster->cpus);
    /// let cpu = cluster.last();
    /// ```
    #[inline]
    pub fn last(&self) -> Option<CpuId> {
        // SAFETY: the borrow is a valid cpumask for the call, which only reads it.
        found(unsafe { bindings::shim_cpumask_last(self.as_raw()) })
    }

    /// The CPUs in the mask, lowest first (C `for_each_cpu(cpu, mask)`).
    ///
    /// Each step reads the mask again, as C does: a CPU that another context sets or clears
    /// during the walk may or may not be seen. The walk stops at `nr_cpu_ids`.
    ///
    /// ```ignore
    /// // C: for_each_cpu(cpu, mask)
    /// //            total += capacity(cpu);
    /// for cpu in mask.iter() {
    ///     total += capacity(cpu);
    /// }
    /// ```
    #[inline]
    pub fn iter(&self) -> Iter<'_> {
        Iter {
            mask: self,
            next: self.first(),
        }
    }

    /// Writes `first & second` into this mask; returns whether it is non-empty
    /// (C `cpumask_and(dst, first, second)`).
    ///
    /// ```ignore
    /// // C: cpumask_and(&available, &cpus_for_pipeline, cpu_online_mask);
    /// available.and(&cpus_for_pipeline, lunar::cpumask::online());
    /// ```
    #[inline]
    pub fn and(&mut self, first: &Cpumask, second: &Cpumask) -> bool {
        // SAFETY: the destination is borrowed exclusively and both sources are valid for the
        // call; the C operation allows any of them to be the same mask.
        unsafe { bindings::shim_cpumask_and(self.as_raw(), first.as_raw(), second.as_raw()) }
    }

    /// Writes `first | second` into this mask (C `cpumask_or(dst, first, second)`).
    #[inline]
    pub fn or(&mut self, first: &Cpumask, second: &Cpumask) {
        // SAFETY: as in `and`.
        unsafe { bindings::shim_cpumask_or(self.as_raw(), first.as_raw(), second.as_raw()) }
    }

    /// Writes `first & !second` into this mask; returns whether it is non-empty
    /// (C `cpumask_andnot(dst, first, second)`).
    #[inline]
    pub fn andnot(&mut self, first: &Cpumask, second: &Cpumask) -> bool {
        // SAFETY: as in `and`.
        unsafe { bindings::shim_cpumask_andnot(self.as_raw(), first.as_raw(), second.as_raw()) }
    }

    /// Writes `first ^ second` into this mask (C `cpumask_xor(dst, first, second)`).
    #[inline]
    pub fn xor(&mut self, first: &Cpumask, second: &Cpumask) {
        // SAFETY: as in `and`.
        unsafe { bindings::shim_cpumask_xor(self.as_raw(), first.as_raw(), second.as_raw()) }
    }

    /// Keeps only the CPUs that are also in `other`; returns whether any is left
    /// (C `cpumask_and(mask, mask, other)`).
    ///
    /// ```ignore
    /// // C: cpumask_and(&gold, &gold, &cpus_for_pipeline);
    /// gold.and_with(&cpus_for_pipeline);
    /// ```
    #[inline]
    pub fn and_with(&mut self, other: &Cpumask) -> bool {
        let this = self.as_raw();
        // SAFETY: the mask is borrowed exclusively and `other` is valid for the call; C allows
        // the destination to be a source.
        unsafe { bindings::shim_cpumask_and(this, this, other.as_raw()) }
    }

    /// Adds the CPUs of `other` (C `cpumask_or(mask, mask, other)`).
    #[inline]
    pub fn or_with(&mut self, other: &Cpumask) {
        let this = self.as_raw();
        // SAFETY: as in `and_with`.
        unsafe { bindings::shim_cpumask_or(this, this, other.as_raw()) }
    }

    /// Removes the CPUs of `other`; returns whether any is left
    /// (C `cpumask_andnot(mask, mask, other)`).
    ///
    /// ```ignore
    /// // C: cpumask_andnot(&gold, &gold, cpu_halt_mask);
    /// gold.andnot_with(halted);
    /// ```
    #[inline]
    pub fn andnot_with(&mut self, other: &Cpumask) -> bool {
        let this = self.as_raw();
        // SAFETY: as in `and_with`.
        unsafe { bindings::shim_cpumask_andnot(this, this, other.as_raw()) }
    }

    /// Flips the CPUs of `other` (C `cpumask_xor(mask, mask, other)`).
    #[inline]
    pub fn xor_with(&mut self, other: &Cpumask) {
        let this = self.as_raw();
        // SAFETY: as in `and_with`.
        unsafe { bindings::shim_cpumask_xor(this, this, other.as_raw()) }
    }

    /// Clears every CPU (C `cpumask_clear()`).
    #[inline]
    pub fn clear_all(&mut self) {
        // SAFETY: the mask is borrowed exclusively for the call.
        unsafe { bindings::shim_cpumask_clear_all(self.as_raw()) }
    }

    /// Whether every CPU of this mask is also in `other` (C `cpumask_subset(mask, other)`).
    ///
    /// ```ignore
    /// // C: if (!cpumask_subset(&cpus_for_pipeline, p->cpus_ptr))
    /// if !cpus_for_pipeline.subset(allowed) {}
    /// ```
    #[inline]
    pub fn subset(&self, other: &Cpumask) -> bool {
        // SAFETY: both borrows are valid cpumasks for the call, which only reads them.
        unsafe { bindings::shim_cpumask_subset(self.as_raw(), other.as_raw()) }
    }

    /// Whether the two masks hold the same CPUs (C `cpumask_equal()`).
    #[inline]
    pub fn equal(&self, other: &Cpumask) -> bool {
        // SAFETY: both borrows are valid cpumasks for the call, which only reads them.
        unsafe { bindings::shim_cpumask_equal(self.as_raw(), other.as_raw()) }
    }

    /// Whether the two masks share a CPU (C `cpumask_intersects()`).
    #[inline]
    pub fn intersects(&self, other: &Cpumask) -> bool {
        intersects(self, other)
    }
}

/// The CPUs of a mask, lowest first: see [`Cpumask::iter`].
pub struct Iter<'a> {
    mask: &'a Cpumask,
    next: Option<CpuId>,
}

impl Iterator for Iter<'_> {
    type Item = CpuId;

    #[inline]
    fn next(&mut self) -> Option<CpuId> {
        let cpu = self.next?;
        self.next = self.mask.next(cpu);
        Some(cpu)
    }
}

impl<'a> IntoIterator for &'a Cpumask {
    type Item = CpuId;
    type IntoIter = Iter<'a>;

    #[inline]
    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

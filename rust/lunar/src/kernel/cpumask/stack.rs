// SPDX-License-Identifier: GPL-2.0

//! Owned stack storage with the same mask view on both kernel branches.

use crate::{
    bindings,
    cpumask::Cpumask, //
};
use core::ops::{
    Deref,
    DerefMut, //
};

/// A zero-initialized CPU mask that never allocates, including CPUMASK_OFFSTACK builds.
///
/// Mutations require an exclusive borrow. Use checked CpuId values with set/clear/test.
/// Large NR_CPUS configurations may prefer CpumaskVar to reduce stack use.
pub struct StackCpumask(bindings::cpumask);

impl StackCpumask {
    /// Creates a mask with no CPUs set.
    pub fn new_zero() -> Self {
        Self(bindings::cpumask::default())
    }
}

impl Default for StackCpumask {
    fn default() -> Self {
        Self::new_zero()
    }
}

impl Deref for StackCpumask {
    type Target = Cpumask;

    fn deref(&self) -> &Cpumask {
        // SAFETY: this value owns a live, initialized, aligned cpumask for the borrow.
        unsafe { Cpumask::as_ref(&self.0) }
    }
}

impl DerefMut for StackCpumask {
    fn deref_mut(&mut self) -> &mut Cpumask {
        // SAFETY: this exclusive borrow owns the initialized cpumask and its entire lifetime.
        unsafe { Cpumask::as_mut_ref(&mut self.0) }
    }
}

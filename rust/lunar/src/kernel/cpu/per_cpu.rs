// SPDX-License-Identifier: GPL-2.0

//! Per-CPU addressing for C allocations and statically initialized Rust values.

use crate::{
    bindings,
    module_param::Scalar, //
};
use core::{
    cell::UnsafeCell,
    marker::PhantomData, //
};

/// A possible CPU, including CPUs currently offline.
#[derive(Clone, Copy)]
pub struct PossibleCpu(u32);

impl PossibleCpu {
    /// Checks membership in the boot-time possible mask with one bit test.
    #[inline]
    pub fn new(cpu: u32) -> Option<Self> {
        CpuMaskRef::possible().contains(cpu).then_some(Self(cpu))
    }

    /// Uses a CPU index already validated by the caller.
    ///
    /// # Safety
    /// The index must be present in the kernel's possible CPU mask.
    #[inline(always)]
    pub const unsafe fn new_unchecked(cpu: u32) -> Self {
        Self(cpu)
    }

    /// Returns the kernel CPU index.
    #[inline(always)]
    pub const fn id(self) -> u32 {
        self.0
    }

    /// Loads the relocation offset for this CPU's per-CPU area after per-CPU setup.
    #[inline(always)]
    pub fn offset(self) -> PerCpuOffset {
        #[cfg(CONFIG_SMP)]
        // SAFETY: A possible CPU indexes the immutable, initialized per-CPU offset table.
        let offset = unsafe {
            core::ptr::addr_of!(bindings::__per_cpu_offset)
                .cast::<usize>()
                .add(self.0 as usize)
                .read()
        };
        #[cfg(not(CONFIG_SMP))]
        let offset = 0;
        PerCpuOffset(offset)
    }
}

/// A read-only view of a full `cpumask` that is stable for the lifetime of the view.
#[derive(Clone, Copy)]
pub struct CpuMaskRef<'a> {
    bits: *const usize,
    _mask: PhantomData<&'a bindings::cpumask>,
}

impl<'a> CpuMaskRef<'a> {
    const WORDS: u32 = bindings::CONFIG_NR_CPUS.div_ceil(usize::BITS);

    /// Borrows a full kernel CPU mask.
    ///
    /// # Safety
    /// The mask must be initialized, and its storage and bits must stay valid and unchanged
    /// for `'a`. Bits outside the configured CPU range must be clear.
    #[inline(always)]
    pub unsafe fn from_raw(mask: *const bindings::cpumask) -> Self {
        // SAFETY: The caller supplies a live full cpumask for the lifetime of this view.
        let bits = unsafe { core::ptr::addr_of!((*mask).bits).cast() };
        Self {
            bits,
            _mask: PhantomData,
        }
    }

    /// Views the possible mask, which is stable after boot CPU setup.
    #[inline(always)]
    pub fn possible() -> CpuMaskRef<'static> {
        // SAFETY: After CPU setup this mask has permanent storage and hotplug cannot change it.
        unsafe { CpuMaskRef::from_raw(core::ptr::addr_of!(bindings::__cpu_possible_mask)) }
    }

    /// Checks one bit without iterating the mask.
    #[inline(always)]
    pub fn contains(self, cpu: u32) -> bool {
        if cpu >= bindings::CONFIG_NR_CPUS {
            return false;
        }
        // SAFETY: The configured index selects a word within the full mask.
        let word = unsafe { self.bits.add((cpu / usize::BITS) as usize).read() };
        word & 1usize.wrapping_shl(cpu) != 0
    }

    /// Iterates set bits in ascending order.
    #[inline(always)]
    pub fn iter(self) -> impl Iterator<Item = u32> + 'a {
        MaskIter {
            mask: self,
            base: 0,
            pending: 0,
        }
    }

    /// Counts the set bits.
    #[inline]
    pub fn weight(self) -> u32 {
        (0..Self::WORDS)
            .map(|word| {
                // SAFETY: Every word index in this range belongs to the full mask.
                unsafe { self.bits.add(word as usize).read() }.count_ones()
            })
            .sum()
    }
}

struct MaskIter<'a> {
    mask: CpuMaskRef<'a>,
    base: u32,
    pending: usize,
}

impl Iterator for MaskIter<'_> {
    type Item = u32;

    #[inline(always)]
    fn next(&mut self) -> Option<u32> {
        while self.pending == 0 {
            if self.base == CpuMaskRef::WORDS {
                return None;
            }
            // SAFETY: The word index is within the mask and its allocation is still borrowed.
            self.pending = unsafe { self.mask.bits.add(self.base as usize).read() };
            self.base = self.base.wrapping_add(1);
        }
        let cpu = self
            .base
            .wrapping_sub(1)
            .wrapping_mul(usize::BITS)
            .wrapping_add(self.pending.trailing_zeros());
        self.pending &= self.pending.wrapping_sub(1);
        Some(cpu)
    }
}

/// The offset to one possible CPU's initialized per-CPU area.
#[derive(Clone, Copy)]
pub struct PerCpuOffset(usize);

impl PerCpuOffset {
    /// Relocates a per-CPU symbol to this CPU. The caller must establish validity before use.
    #[inline(always)]
    pub fn ptr<T>(self, symbol: *mut T) -> *mut T {
        (symbol as usize).wrapping_add(self.0) as *mut T
    }
}

/// Storage for a Rust `static` in `.data..percpu`, with one initialized value per CPU.
///
/// Define the static with `#[link_section = ".data..percpu"]` and use [`Self::slot`]
/// to access the live copies after per-CPU setup. `T` must be an initializer that Linux
/// may duplicate by copying its bytes, such as counters or zero-initialized atomics.
#[repr(transparent)]
pub struct PerCpuValue<T>(UnsafeCell<T>);

// SAFETY: Shared access only yields a raw slot pointer. Slot access and synchronization are
// the caller's responsibility, just as for a kernel DEFINE_PER_CPU definition.
unsafe impl<T: Send> Sync for PerCpuValue<T> {}

impl<T> PerCpuValue<T> {
    /// Initializes the per-CPU template.
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    /// Returns a raw pointer to the slot at the given offset.
    #[inline(always)]
    pub fn slot(&self, offset: PerCpuOffset) -> *mut T {
        offset.ptr(self.0.get())
    }
}

/// A borrowed view of a per-CPU allocation that never lends references to individual slots.
pub struct PerCpu<'a, T> {
    symbol: *const T,
    _borrow: PhantomData<&'a UnsafeCell<T>>,
}

impl<'a, T> PerCpu<'a, T> {
    /// Borrows a C `__percpu` symbol.
    ///
    /// # Safety
    /// `symbol` must be the base of a C per-CPU allocation of `T`, with one initialized and
    /// correctly aligned slot per possible CPU. The allocation must remain live for `'a`.
    #[inline]
    pub const unsafe fn from_raw(symbol: *const T) -> Self {
        Self {
            symbol,
            _borrow: PhantomData,
        }
    }
}

impl<T: Scalar> PerCpu<'_, T> {
    /// Takes a `READ_ONCE` snapshot of a possible CPU's slot, including offline CPUs.
    ///
    /// This does not pin a CPU or synchronize with writers. Returns `None` for an absent CPU.
    #[inline]
    pub fn read(&self, cpu: u32) -> Option<T> {
        let slot = PossibleCpu::new(cpu)?.offset().ptr(self.symbol.cast_mut());
        // SAFETY: The constructor guarantees live and aligned scalar storage for this CPU.
        Some(unsafe { T::read(slot) })
    }
}

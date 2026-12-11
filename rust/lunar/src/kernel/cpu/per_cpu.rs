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

/// Storage for a Rust `static` in `.data..percpu` whose symbol C code also names (C
/// `DECLARE_PER_CPU()` of a `#[no_mangle]` static), with one initialized value per CPU.
///
/// Define the static with `#[link_section = ".data..percpu"]` and use [`Self::slot`]
/// to access the live copies after per-CPU setup. `T` must be an initializer that Linux
/// may duplicate by copying its bytes, such as counters or zero-initialized atomics.
/// A per-CPU variable that only Rust names is declared with [`per_cpu!`](crate::per_cpu!).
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

/// An owned per-CPU allocation with one `T` for every possible CPU (C `alloc_percpu()`).
///
/// Every slot is reachable only through shared references, so `T` keeps its counters in atomics
/// (Relaxed loads and stores compile to the plain accesses of the C code). The CPU that owns a
/// slot updates it through [`Self::this`] while pinned; any CPU may read or reset the slots of
/// all possible CPUs, offline ones included, through [`Self::iter`] or [`Self::on`], as C does
/// with `per_cpu_ptr()` and no lock. Dropping the box drops every slot and frees the
/// allocation.
///
/// ```ignore
/// // C: struct stats __percpu *s = alloc_percpu(struct stats);
/// //    local_irq_save(flags); this_cpu_ptr(s)->hits++; local_irq_restore(flags);
/// //    for_each_possible_cpu(cpu) sum += per_cpu_ptr(s, cpu)->hits;
/// //    free_percpu(s);
/// struct Stats {
///     hits: AtomicU64,
/// }
///
/// let stats = PerCpuBox::new(|| Stats { hits: AtomicU64::new(0) })?;
/// {
///     let pin = IrqPreemptGuard::new();
///     let mine = stats.this(&pin);
///     mine.hits.store(mine.hits.load(Relaxed) + 1, Relaxed);
/// }
/// let sum: u64 = stats.iter().map(|s| s.hits.load(Relaxed)).sum();
/// ```
pub struct PerCpuBox<T: Sync> {
    base: core::ptr::NonNull<T>,
}

// SAFETY: The box owns its slots, which are only shared as `&T`; moving the owner to another
// task moves the right to drop them.
unsafe impl<T: Send + Sync> Send for PerCpuBox<T> {}

// SAFETY: Sharing the box only shares `&T`, which `T: Sync` allows on every CPU.
unsafe impl<T: Sync> Sync for PerCpuBox<T> {}

impl<T: Sync> PerCpuBox<T> {
    /// Allocates the slots with `GFP_KERNEL` and fills each with `init()`.
    ///
    /// Returns `ENOMEM` when the allocation fails. Process context only: it may sleep. The
    /// allocation goes to `pcpu_alloc_noprof()`, the function behind the C macro, so it carries
    /// no allocation profiling tag. A zero-sized `T` does not compile: the per-CPU allocator
    /// refuses a size of 0.
    pub fn new(init: impl Fn() -> T) -> kernel::error::Result<Self> {
        const {
            assert!(
                core::mem::size_of::<T>() != 0,
                "PerCpuBox needs a slot of at least one byte"
            )
        };
        // SAFETY: A plain allocation request; pcpu_alloc_noprof() returns NULL on failure and
        // otherwise zeroed, aligned storage of `size` bytes for every possible CPU.
        let base = unsafe {
            bindings::pcpu_alloc_noprof(
                core::mem::size_of::<T>(),
                core::mem::align_of::<T>(),
                false,
                bindings::GFP_KERNEL,
            )
        };
        let base: core::ptr::NonNull<T> =
            core::ptr::NonNull::new(base.cast()).ok_or(kernel::error::code::ENOMEM)?;
        for cpu in CpuMaskRef::possible().iter() {
            // SAFETY: Every possible CPU has an aligned, writable slot that nothing shares yet.
            unsafe { PossibleCpu(cpu).offset().ptr(base.as_ptr()).write(init()) };
        }
        Ok(Self { base })
    }

    /// The slot of a possible CPU (C `per_cpu_ptr()`).
    #[inline]
    pub fn on(&self, cpu: PossibleCpu) -> &T {
        // SAFETY: `new` initialized the slot of every possible CPU; it lives as long as `self`.
        unsafe { &*cpu.offset().ptr(self.base.as_ptr()) }
    }

    /// The slots of the possible CPUs in ascending CPU order (C `for_each_possible_cpu()`).
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        CpuMaskRef::possible()
            .iter()
            .map(move |cpu| self.on(PossibleCpu(cpu)))
    }

    /// The slot of the CPU the task runs on at the call (C `raw_cpu_ptr()`), in any context.
    /// The task may move to another CPU while it uses the slot, so this suits updates that only
    /// the sum over all CPUs needs, made with atomic operations.
    #[inline]
    pub fn raw_cpu(&self) -> &T {
        // SAFETY: raw_smp_processor_id() returns a possible CPU.
        let cpu = unsafe { PossibleCpu::new_unchecked(crate::cpu::raw_id()) };
        self.on(cpu)
    }

    /// The slot of the CPU that the pinned task runs on (C `this_cpu_ptr()` with preemption
    /// disabled). The borrow ends with the pin, after which the task may run elsewhere.
    #[inline]
    pub fn this<'a>(&'a self, pin: &'a impl super::Pinned) -> &'a T {
        self.on(super::this(pin))
    }
}

impl<T: Sync> Drop for PerCpuBox<T> {
    fn drop(&mut self) {
        for cpu in CpuMaskRef::possible().iter() {
            // SAFETY: Each slot holds a value written by `new`; nothing borrows it any more.
            unsafe { core::ptr::drop_in_place(PossibleCpu(cpu).offset().ptr(self.base.as_ptr())) };
        }
        // SAFETY: The base came from pcpu_alloc_noprof() and is freed once.
        unsafe { bindings::free_percpu(self.base.as_ptr().cast()) };
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.

/// A value that the kernel may copy byte by byte into every CPU's area: a fresh value holds no
/// address that matters and owns nothing, so each copy is a valid, independent value.
///
/// The `init` of [`per_cpu!`](crate::per_cpu!) needs it. A module's per-CPU template is copied
/// without its relocations, so an address in it (a reference, a function pointer, a `CStr`)
/// would read as null in every copy. Integers, `bool`, the atomics, `Cell`, `UnsafeCell`,
/// arrays of plain values, [`RawSpin`](crate::sync::RawSpin) around a plain value,
/// [`cpumask::Static`](crate::cpumask::Static), [`StopWork`](super::StopWork) and
/// [`rcu::Ptr`](crate::sync::rcu::Ptr) implement it; derive it for a struct whose fields do:
///
/// ```ignore
/// #[derive(lunar::cpu::Plain)]
/// struct Samples {
///     count: u64,
///     last: AtomicU64,
/// }
/// ```
///
/// The derive needs a struct without generics, and a tuple struct of at most 16 fields. Derive
/// it only for a struct that has no invariant of its own beyond its fields' (the same caution
/// as for `Clone`: a handle that owns a resource by its index must derive neither).
///
/// # Safety
/// A fresh value, as a constant expression builds it and before any code uses it, must stay
/// valid when its bytes are copied any number of times, also when every address in it reads as
/// null in the copies, and each copy must be a fresh value of its own that shares nothing the
/// type's safety relies on with the others. Only such values are copied: the template of a
/// per-CPU static is evaluated at compile time, and no code reads or writes it. A value that
/// code has used (a locked lock, a queued work, a published pointer) promises nothing.
pub unsafe trait Plain {}

macro_rules! plain {
    ($($ty:ty),* $(,)?) => {
        $(
            // SAFETY: a value of this type is its bytes, with no address and no ownership.
            unsafe impl Plain for $ty {}
        )*
    };
}

plain!(
    (),
    bool,
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize,
    core::sync::atomic::AtomicBool,
    core::sync::atomic::AtomicU8,
    core::sync::atomic::AtomicU16,
    core::sync::atomic::AtomicU32,
    core::sync::atomic::AtomicU64,
    core::sync::atomic::AtomicUsize,
    core::sync::atomic::AtomicI8,
    core::sync::atomic::AtomicI16,
    core::sync::atomic::AtomicI32,
    core::sync::atomic::AtomicI64,
    core::sync::atomic::AtomicIsize,
);

// SAFETY: an array of plain values is their bytes.
unsafe impl<T: Plain, const N: usize> Plain for [T; N] {}

// SAFETY: a cell is its value's bytes.
unsafe impl<T: Plain> Plain for UnsafeCell<T> {}

// SAFETY: a cell is its value's bytes.
unsafe impl<T: Plain> Plain for core::cell::Cell<T> {}

/// The backend of `#[derive(lunar::cpu::Plain)]`.
///
/// Every arm ends in `@check`, which implements the trait only when an exhaustive pattern names
/// every field of the real struct and each field's real type is `Plain`. What the caller writes
/// for the fields only feeds that pattern: a missing, extra or private field, a union or an enum
/// fails to compile, and the field types come from the struct, not from the input.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __plain {
    ($(#[$attr:meta])* $vis:vis struct $name:ident {
        $($(#[$field_attr:meta])* $field_vis:vis $field:ident: $ty:ty),* $(,)?
    }) => {
        $crate::__plain!(@check $name { $($field)* });
    };
    ($(#[$attr:meta])* $vis:vis struct $name:ident (
        $($(#[$field_attr:meta])* $field_vis:vis $ty:ty),* $(,)?
    );) => {
        $crate::__plain!(
            @tuple $name [$($ty,)*] [] [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15]
        );
    };
    ($(#[$attr:meta])* $vis:vis struct $name:ident;) => {
        $crate::__plain!(@check $name {});
    };
    (@tuple $name:ident [] [$($index:tt)*] [$($unused:tt)*]) => {
        $crate::__plain!(@check $name { $($index)* });
    };
    (@tuple $name:ident [$ty:ty, $($rest:ty,)*] [$($index:tt)*] [$next:tt $($unused:tt)*]) => {
        $crate::__plain!(@tuple $name [$($rest,)*] [$($index)* $next] [$($unused)*]);
    };
    (@check $name:ident { $($field:tt)* }) => {
        // SAFETY: the exhaustive pattern below names every field of the struct, and the field
        // accesses check that the real type of each is Plain.
        unsafe impl $crate::cpu::Plain for $name {}
        const _: () = {
            const fn plain<T: $crate::cpu::Plain>(_: *const T) {}
            #[allow(dead_code, reason = "never called; reported only where the macro is local")]
            const fn fields(value: &$name) {
                let $name { $($field: _),* } = value;
                $(plain(::core::ptr::addr_of!(value.$field));)*
            }
        };
    };
}

/// The template of a [`PerCpuVar`] in `.data..percpu`; used by [`per_cpu!`](crate::per_cpu!).
///
/// Nothing borrows it: the template of vmlinux is freed with the init memory after boot, so
/// [`PerCpuVar`] keeps only its address.
#[doc(hidden)]
#[repr(transparent)]
pub struct __Template<T>(UnsafeCell<T>);

// SAFETY: no code reads or writes the template; only its address is taken.
unsafe impl<T> Sync for __Template<T> {}

impl<T> __Template<T> {
    /// The module loader caps the alignment of the per-CPU area at the page size.
    const ALIGNED: () = assert!(
        core::mem::align_of::<T>() <= 4096,
        "a per-CPU value can be aligned to at most 4096 bytes",
    );

    /// A template initialized with `value`.
    ///
    /// # Safety
    /// The value must only initialize a `static` placed in `.data..percpu` (plain data without
    /// `CONFIG_SMP`), as `per_cpu!` does.
    pub const unsafe fn new(value: T) -> Self
    where
        T: Plain,
    {
        let () = Self::ALIGNED;
        Self(UnsafeCell::new(value))
    }

    /// An all-zero template.
    ///
    /// # Safety
    /// As for [`new`](Self::new).
    pub const unsafe fn zeroed() -> Self
    where
        T: crate::compat::Zeroable,
    {
        let () = Self::ALIGNED;
        // SAFETY: Zeroable promises that all-zero bytes are a valid T, and copies of zero bytes
        // hold no address.
        Self(UnsafeCell::new(unsafe { core::mem::zeroed() }))
    }
}

/// A per-CPU variable that Rust defines (C `DEFINE_PER_CPU()`): one copy of `T` for every
/// possible CPU. Declare it with [`per_cpu!`](crate::per_cpu!), which places the template in
/// `.data..percpu`; there is no other way to make one.
///
/// | lunar | C |
/// |---|---|
/// | `lunar::per_cpu! { HITS { type: AtomicU64, init: AtomicU64::new(0), }, }` | `DEFINE_PER_CPU(atomic64_t, hits);` |
/// | `HITS.on(cpu)` | `per_cpu_ptr(&hits, cpu)` |
/// | `HITS.this(&pin)` | `this_cpu_ptr(&hits)` with preemption disabled |
///
/// The copies are shared between CPUs (another CPU may reach any copy with [`on`](Self::on)),
/// so the accessors need `T: Sync` and change the value through its interior mutability:
/// atomics, or a [`RawSpin`](crate::sync::RawSpin) around plain data.
///
/// The `init` of the declaration is a template that the kernel copies byte by byte into every
/// CPU's area (at boot for vmlinux, at load for a module, without relocations), so it must be
/// [`Plain`]; left out, the copies start zeroed. Only the copies of possible CPUs exist: the
/// template of vmlinux is freed with the init memory after boot, so there is no slot for a CPU
/// outside the possible mask, which is why the accessors take a [`PossibleCpu`] or a
/// [`Pinned`](super::Pinned) proof. The handle itself lives in ordinary memory and holds the
/// template's address, which no code dereferences.
///
/// ```ignore
/// lunar::per_cpu! {
///     HITS {
///         type: AtomicU64,
///         init: AtomicU64::new(0),
///     },
/// }
///
/// // C: preempt_disable(); atomic64_inc(this_cpu_ptr(&hits)); preempt_enable();
/// let pin = lunar::sync::PreemptGuard::new();
/// HITS.this(&pin).fetch_add(1, Ordering::Relaxed);
/// // C: for_each_possible_cpu(cpu) sum += atomic64_read(per_cpu_ptr(&hits, cpu));
/// let sum: u64 = lunar::cpu::possible_cpus()
///     .filter_map(PossibleCpu::new)
///     .map(|cpu| HITS.on(cpu).load(Ordering::Relaxed))
///     .sum();
/// ```
pub struct PerCpuVar<T> {
    template: *mut T,
}

// SAFETY: A shared reference reaches the copies only through `on` and `this`, which require
// `T: Sync`, or as a raw pointer through `slot`, whose use is the caller's responsibility.
unsafe impl<T: Send> Sync for PerCpuVar<T> {}

impl<T: 'static> PerCpuVar<T> {
    /// The handle of a per-CPU static; used by [`per_cpu!`](crate::per_cpu!).
    ///
    /// # Safety
    /// `template` is the address of a `static` template in `.data..percpu` (plain data without
    /// `CONFIG_SMP`), as `per_cpu!` defines it.
    #[doc(hidden)]
    pub const unsafe fn __new(template: *const __Template<T>) -> Self {
        Self {
            template: UnsafeCell::raw_get(template.cast()),
        }
    }

    /// The copy of a possible CPU, including an offline one (C `per_cpu_ptr()`).
    #[inline(always)]
    pub fn on(&self, cpu: PossibleCpu) -> &'static T
    where
        T: Sync,
    {
        // SAFETY: Only per_cpu! constructs Self, from the address of a template in
        // `.data..percpu`, so that address relocated by a possible CPU's offset is that CPU's
        // copy. The copies of possible CPUs are initialized from the Plain (or zeroed) template
        // and never freed (a module's go with the module, with its statics), and T: Sync
        // allows sharing them.
        unsafe { &*self.slot(cpu.offset()) }
    }

    /// The copy of the CPU that the pinned task runs on (C `this_cpu_ptr()` with preemption
    /// disabled). The borrow ends with the pin, after which the task may run elsewhere.
    #[inline(always)]
    pub fn this<'a>(&self, pin: &'a impl super::Pinned) -> &'a T
    where
        T: Sync,
    {
        self.on(super::this(pin))
    }

    /// A raw pointer to the copy at `offset`, for code that synchronizes the copies itself.
    #[inline(always)]
    pub fn slot(&self, offset: PerCpuOffset) -> *mut T {
        offset.ptr(self.template)
    }
}

/// The definitions of [`per_cpu!`](crate::per_cpu!).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __per_cpu {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident, ty: ($($ty:tt)*),
         init: [$($init:tt)*], },)*) => {
        $($crate::__per_cpu!(@one [$($attrs)*] [$vis] $name ($($ty)*) [$($init)*]);)*
    };
    (@one [$($attrs:tt)*] [$vis:vis] $name:ident ($($ty:tt)*) []) => {
        $($attrs)*
        $vis static $name: $crate::cpu::PerCpuVar<$($ty)*> = {
            #[cfg_attr(CONFIG_SMP, link_section = ".data..percpu")]
            static TEMPLATE: $crate::cpu::__Template<$($ty)*> =
                // SAFETY: a static in `.data..percpu` (plain data without SMP).
                unsafe { $crate::cpu::__Template::zeroed() };
            // SAFETY: the address of the per-CPU template above.
            unsafe { $crate::cpu::PerCpuVar::__new(::core::ptr::addr_of!(TEMPLATE)) }
        };
    };
    (@one [$($attrs:tt)*] [$vis:vis] $name:ident ($($ty:tt)*) [$($init:tt)+]) => {
        $($attrs)*
        $vis static $name: $crate::cpu::PerCpuVar<$($ty)*> = {
            #[cfg_attr(CONFIG_SMP, link_section = ".data..percpu")]
            static TEMPLATE: $crate::cpu::__Template<$($ty)*> = {
                let value: $($ty)* = $($init)+;
                // SAFETY: a static in `.data..percpu` (plain data without SMP).
                unsafe { $crate::cpu::__Template::new(value) }
            };
            // SAFETY: the address of the per-CPU template above.
            unsafe { $crate::cpu::PerCpuVar::__new(::core::ptr::addr_of!(TEMPLATE)) }
        };
    };
}

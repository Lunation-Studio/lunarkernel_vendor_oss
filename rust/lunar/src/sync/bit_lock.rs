// SPDX-License-Identifier: GPL-2.0

//! Spin locks kept in one bit of a word (C `bit_spin_lock()`), with a lockdep class.

use crate::bindings;
use core::{
    ffi::CStr,
    marker::PhantomData,
    sync::atomic::{
        AtomicU8,
        AtomicUsize,
        Ordering, //
    }, //
};
use kernel::{
    prelude::*,
    types::Opaque, //
};

/// One bit of a word used as a spin lock (C `bit_spin_lock()`), and the lockdep class of every
/// lock taken through it. Lockdep sees all of them as one lock, as C locks that share a
/// `lock_class_key`, and checks them as spin locks: nothing under one may sleep.
///
/// ```ignore
/// static HEADS: BitLockClass = BitLockClass::new(c"list_head", 30);
///
/// HEADS.init()?; // lockdep_init_map_wait(&map, "list_head", &key, 0, LD_WAIT_SPIN)
/// let guard = HEADS.lock(&word); // lock_map_acquire(&map); bit_spin_lock(30, &word)
/// drop(guard); // lock_map_release(&map); bit_spin_unlock(30, &word)
/// ```
///
/// A held lock disables preemption. The other bits of the word stay usable: the holder may
/// store the whole word with the lock bit set, and others may change it only through atomic
/// read-modify-writes, which never clear the bit. A plain store of the word by a task that does
/// not hold the lock would.
pub struct BitLockClass {
    name: &'static CStr,
    bit: u32,
    ready: AtomicU8,
    map: Opaque<bindings::lockdep_map>,
    key: Opaque<bindings::lock_class_key>,
}

// SAFETY: `init` writes the map once, before any lock; afterwards lockdep updates it under its
// own lock. The class holds no other mutable state.
unsafe impl Sync for BitLockClass {}

impl BitLockClass {
    /// Declares the class of the locks in bit `bit`, named `name` in lockdep reports. Keep it
    /// in a `static`: lockdep accepts a class key only in static storage. A `bit` outside the
    /// word does not compile in a static.
    pub const fn new(name: &'static CStr, bit: u32) -> Self {
        assert!(bit < usize::BITS, "the lock bit lies outside the word");
        Self {
            name,
            bit,
            ready: AtomicU8::new(0),
            // Lockdep expects uninitialized memory for a statically allocated key (as the
            // kernel crate's `static_lock_class!`); it uses only the key's address.
            map: Opaque::uninit(),
            key: Opaque::uninit(),
        }
    }

    /// Registers the class with lockdep. Call it once, before the first lock; a second call
    /// does nothing and one racing with the first fails with `EBUSY`.
    pub fn init(&'static self) -> Result {
        match self
            .ready
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Acquire)
        {
            Ok(_) => (),
            Err(2) => return Ok(()),
            Err(_) => return Err(EBUSY),
        }
        // SAFETY: This caller alone initializes the map, at its permanent address, before any
        // lock uses it; the key lives in the same static.
        unsafe {
            bindings::bit_lock_init(self.map.get(), self.name.as_ptr().cast(), self.key.get())
        };
        self.ready.store(2, Ordering::Release);
        Ok(())
    }

    /// Takes the lock in `word`, spinning while another task holds it. Panics before `init`
    /// when lockdep is on.
    #[inline]
    pub fn lock<'a>(&'static self, word: &'a AtomicUsize) -> BitLockGuard<'a> {
        #[cfg(CONFIG_LOCKDEP)]
        assert_eq!(self.ready.load(Ordering::Acquire), 2);
        // SAFETY: The bit lies in the word (`new`), and the map is initialized (or has no
        // fields without lockdep).
        unsafe { raw::lock(word, self.bit, self.map.get()) };
        BitLockGuard {
            class: self,
            word,
            _not_send: PhantomData,
        }
    }
}

/// A held bit lock; dropping it unlocks (C `bit_spin_unlock()`). It stays on the task that took
/// the lock, which cannot migrate while it holds it.
pub struct BitLockGuard<'a> {
    class: &'static BitLockClass,
    word: &'a AtomicUsize,
    _not_send: PhantomData<*mut ()>,
}

impl<'a> BitLockGuard<'a> {
    /// The guard of a lock that this task took through `class` without keeping a guard, as C
    /// code does when it calls lock and unlock functions of its own.
    ///
    /// # Safety
    ///
    /// The current task holds the lock of `class` in `word`, and nothing else unlocks it while
    /// the guard lives.
    pub unsafe fn assume(class: &'static BitLockClass, word: &'a AtomicUsize) -> Self {
        Self {
            class,
            word,
            _not_send: PhantomData,
        }
    }

    /// The locked word.
    #[inline]
    pub fn word(&self) -> &'a AtomicUsize {
        self.word
    }
}

impl Drop for BitLockGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: The guard stands for this task's hold of the lock in the word, which it
        // releases once.
        unsafe { raw::unlock(self.word, self.class.bit, self.class.map.get()) };
    }
}

/// The C helpers, which add the lockdep calls, the debug checks and the sanitizer checks of the
/// C inline functions.
#[cfg(not(all(
    CONFIG_ARM64,
    CONFIG_PREEMPTION,
    not(CONFIG_PREEMPT_DYNAMIC),
    not(CONFIG_DEBUG_LOCK_ALLOC),
    not(CONFIG_DEBUG_PREEMPT),
    not(CONFIG_TRACE_PREEMPT_TOGGLE),
    not(CONFIG_DEBUG_SPINLOCK),
    not(CONFIG_KASAN_GENERIC),
    not(CONFIG_KASAN_SW_TAGS),
    not(CONFIG_KCSAN),
)))]
mod raw {
    use crate::bindings;
    use core::sync::atomic::AtomicUsize;

    /// # Safety
    ///
    /// `bit` lies in the word and `map` is the initialized map of the lock's class.
    #[inline]
    pub(super) unsafe fn lock(word: &AtomicUsize, bit: u32, map: *mut bindings::lockdep_map) {
        // SAFETY: The word is a live, aligned `unsigned long`; the caller vouches for the rest.
        unsafe { bindings::bit_lock(word.as_ptr(), bit, map) };
    }

    /// # Safety
    ///
    /// This task holds the lock, which `map` tracks.
    #[inline]
    pub(super) unsafe fn unlock(word: &AtomicUsize, bit: u32, map: *mut bindings::lockdep_map) {
        // SAFETY: The word is a live, aligned `unsigned long`; the caller vouches for the rest.
        unsafe { bindings::bit_unlock(word.as_ptr(), bit, map) };
    }
}

/// `bit_spin_lock()` and `bit_spin_unlock()` inline, for arm64 kernels with full preemption and
/// without lock or preempt debugging or sanitizers, where the C functions add nothing to the
/// preempt count update and the atomic operation: a call to the C helpers would cost more than
/// the lock itself.
#[cfg(all(
    CONFIG_ARM64,
    CONFIG_PREEMPTION,
    not(CONFIG_PREEMPT_DYNAMIC),
    not(CONFIG_DEBUG_LOCK_ALLOC),
    not(CONFIG_DEBUG_PREEMPT),
    not(CONFIG_TRACE_PREEMPT_TOGGLE),
    not(CONFIG_DEBUG_SPINLOCK),
    not(CONFIG_KASAN_GENERIC),
    not(CONFIG_KASAN_SW_TAGS),
    not(CONFIG_KCSAN),
))]
mod raw {
    use crate::{
        arm64::has_lse,
        bindings,
        cpu::thread_info, //
    };
    use core::{
        ptr::addr_of_mut,
        sync::atomic::{
            AtomicUsize,
            Ordering, //
        }, //
    };

    /// # Safety
    ///
    /// `bit` lies in the word.
    #[inline(always)]
    pub(super) unsafe fn lock(word: &AtomicUsize, bit: u32, _map: *mut bindings::lockdep_map) {
        let mask = 1 << (bit % usize::BITS);
        preempt_disable();
        // C `test_and_set_bit_lock()`: look before the atomic operation.
        while word.load(Ordering::Relaxed) & mask != 0 || fetch_or_acquire(word, mask) & mask != 0 {
            preempt_enable();
            while word.load(Ordering::Relaxed) & mask != 0 {
                cpu_relax();
            }
            preempt_disable();
        }
    }

    /// # Safety
    ///
    /// This task holds the lock.
    #[inline(always)]
    pub(super) unsafe fn unlock(word: &AtomicUsize, bit: u32, _map: *mut bindings::lockdep_map) {
        // C `clear_bit_unlock()`.
        clear_release(word, 1 << (bit % usize::BITS));
        preempt_enable();
    }

    /// Sets the bits of `mask` with acquire ordering and returns the old word (C
    /// `atomic_long_fetch_or_acquire()`).
    #[inline(always)]
    fn fetch_or_acquire(word: &AtomicUsize, mask: usize) -> usize {
        if has_lse() {
            let old: usize;
            // SAFETY: An atomic read-modify-write of a live, aligned word with acquire
            // ordering, which the CPUs support (`has_lse`); the default clobbers keep the
            // compiler from moving memory accesses across it.
            unsafe {
                core::arch::asm!(
                    ".arch_extension lse",
                    "ldseta {mask}, {old}, [{word}]",
                    mask = in(reg) mask,
                    old = lateout(reg) old,
                    word = in(reg) word.as_ptr(),
                    options(nostack, preserves_flags),
                )
            };
            return old;
        }
        word.fetch_or(mask, Ordering::Acquire)
    }

    /// Clears the bits of `mask` with release ordering (C `atomic_long_andnot_release()`, with
    /// `stclrl`, the form of its `ldclrl` that drops the old value).
    #[inline(always)]
    fn clear_release(word: &AtomicUsize, mask: usize) {
        if has_lse() {
            // SAFETY: As in `fetch_or_acquire`, with release ordering.
            unsafe {
                core::arch::asm!(
                    ".arch_extension lse",
                    "stclrl {mask}, [{word}]",
                    mask = in(reg) mask,
                    word = in(reg) word.as_ptr(),
                    options(nostack, preserves_flags),
                )
            };
            return;
        }
        word.fetch_and(!mask, Ordering::Release);
    }

    /// C `preempt_disable()`: `__preempt_count_add(1)` and a compiler barrier.
    #[inline(always)]
    fn preempt_disable() {
        let info = thread_info();
        // SAFETY: Only the running task changes its count; an interrupt that changes it puts
        // it back before it returns, so a plain read-modify-write is enough, as in C.
        unsafe {
            let count = addr_of_mut!((*info).__bindgen_anon_1.preempt.count);
            count.write_volatile(count.read_volatile().wrapping_add(1));
        }
        barrier();
    }

    /// C `preempt_enable()`: a compiler barrier, `__preempt_count_dec_and_test()`, and a
    /// reschedule when the count reaches zero with a reschedule pending.
    #[inline(always)]
    fn preempt_enable() {
        barrier();
        let info = thread_info();
        // SAFETY: As in `preempt_disable`. The 64-bit word holds the count in its low half and
        // the inverted need-resched flag in its high half (arm64 asm/preempt.h); only the count
        // is written back, and the word is read again in case an interrupt cleared the flag.
        let resched = unsafe {
            let both = addr_of_mut!((*info).__bindgen_anon_1.preempt_count);
            let count = addr_of_mut!((*info).__bindgen_anon_1.preempt.count);
            let left = both.read_volatile().wrapping_sub(1);
            count.write_volatile(left as u32);
            left == 0 || both.read_volatile() == 0
        };
        if resched {
            // SAFETY: Preemption is enabled again and a reschedule is pending: the condition
            // under which C `preempt_enable()` calls it.
            unsafe { bindings::preempt_schedule() };
        }
    }

    /// C `barrier()`.
    #[inline(always)]
    fn barrier() {
        // SAFETY: An empty asm without `nomem`, which the compiler must take as reading and
        // writing any memory.
        unsafe { core::arch::asm!("", options(nostack, preserves_flags)) };
    }

    /// C `cpu_relax()` on arm64.
    #[inline(always)]
    fn cpu_relax() {
        // SAFETY: A hint with no effect on memory; the default clobbers make it a compiler
        // barrier, as the C `asm volatile("yield" ::: "memory")`.
        unsafe { core::arch::asm!("yield", options(nostack, preserves_flags)) };
    }
}

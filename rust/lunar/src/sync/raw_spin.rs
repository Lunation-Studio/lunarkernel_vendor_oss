// SPDX-License-Identifier: GPL-2.0

//! A statically initialized `raw_spinlock_t` and the data it protects.

use crate::{
    bindings,
    c_owned::{
        RawSpinGuard as CGuard,
        RawSpinIrqGuard as CIrqGuard,
        RawSpinIrqOffGuard as CIrqOffGuard,
        RawSpinLock, //
    }, //
};
use core::ffi::CStr;
use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    ops::{
        Deref,
        DerefMut, //
    }, //
};
use kernel::types::Opaque;

/// A kernel raw spinlock (`raw_spinlock_t`) and the data it protects, initialized at compile
/// time like C `DEFINE_RAW_SPINLOCK()`: no init call, so it works as a plain `static` and as the
/// type of a [`per_cpu!`](crate::per_cpu!) variable.
///
/// | lunar | C |
/// |---|---|
/// | `static S: RawSpin<T> = RawSpin::new(c"s", v);` | `static DEFINE_RAW_SPINLOCK(s);` |
/// | `S.lock()` / drop | `raw_spin_lock()` / `raw_spin_unlock()` |
/// | `S.try_lock()` / drop | `raw_spin_trylock()` / `raw_spin_unlock()` |
/// | `S.lock_irq()` / drop | `raw_spin_lock_irq()` / `raw_spin_unlock_irq()` |
/// | `S.lock_irqsave()` / drop | `raw_spin_lock_irqsave()` / `raw_spin_unlock_irqrestore()` |
///
/// The guards give `&mut T` while the lock is held, cannot leave the task that took the lock
/// (they are neither `Send` nor `Sync`) and implement [`Pinned`](crate::cpu::Pinned), because a
/// held raw spinlock keeps preemption disabled. Never sleep while holding one.
///
/// ```ignore
/// static STATS: RawSpin<Stats> = RawSpin::new(c"stats", Stats::new());
///
/// // C: raw_spin_lock_irqsave(&stats_lock, flags); stats.count++; raw_spin_unlock_irqrestore(..);
/// STATS.lock_irqsave().count += 1;
/// ```
///
/// Like `DEFINE_RAW_SPINLOCK()`, it is meant for static storage. Lockdep, when enabled, keys an
/// initialized-at-compile-time lock by its address (for a per-CPU variable, by the address of
/// the boot CPU's copy, so all CPUs' copies share one class). A lock outside static or per-CPU
/// storage makes lockdep report a non-static key and turn itself off for the rest of the boot.
/// The copies of a per-CPU lock in a module have no lockdep name (the loader does not relocate
/// the template), and lockdep names their class after the key instead.
#[repr(C)]
pub struct RawSpin<T> {
    lock: Opaque<bindings::raw_spinlock>,
    value: UnsafeCell<T>,
}

// SAFETY: The lock serializes all access to T, which may thus be used from any CPU when it can
// be sent there.
unsafe impl<T: Send> Sync for RawSpin<T> {}

// SAFETY: Moving the owner moves an unlocked lock (no guard can borrow it) and the data.
unsafe impl<T: Send> Send for RawSpin<T> {}

// SAFETY: a fresh lock is unlocked, which is plain words; its only address, the lockdep name,
// may read as null (lockdep then names the class after the key). A fresh T is plain.
unsafe impl<T: crate::cpu::Plain> crate::cpu::Plain for RawSpin<T> {}

// The lock comes first and is the C type unchanged, as when C embeds a `raw_spinlock_t`.
const _: () = {
    use core::mem::{
        offset_of,
        size_of, //
    };
    assert!(offset_of!(RawSpin<u64>, lock) == 0);
    assert!(size_of::<Opaque<bindings::raw_spinlock>>() == size_of::<bindings::raw_spinlock>());
};

// Without debug fields the lock is the bare queued spinlock word, whose unlocked value is zero.
#[cfg(all(CONFIG_SMP, not(CONFIG_DEBUG_SPINLOCK), not(CONFIG_DEBUG_LOCK_ALLOC)))]
const _: () = assert!(core::mem::size_of::<bindings::raw_spinlock>() == 4);

/// The value of C `__RAW_SPIN_LOCK_UNLOCKED(name)` for this kernel configuration.
pub(crate) const fn unlocked(name: &'static CStr) -> bindings::raw_spinlock {
    // SAFETY: raw_spinlock holds integers and raw pointers only; all zero is the unlocked
    // `__ARCH_SPIN_LOCK_UNLOCKED` of the SMP queued spinlock and zero debug and lockdep fields.
    let lock: bindings::raw_spinlock = unsafe { MaybeUninit::zeroed().assume_init() };
    // include/linux/spinlock_types_up.h: the UP debug lock is unlocked at 1.
    #[cfg(all(not(CONFIG_SMP), CONFIG_DEBUG_SPINLOCK))]
    let lock = {
        let mut lock = lock;
        lock.raw_lock.slock = 1;
        lock
    };
    // SPIN_DEBUG_INIT(): .magic = SPINLOCK_MAGIC, .owner_cpu = -1, .owner = SPINLOCK_OWNER_INIT.
    #[cfg(CONFIG_DEBUG_SPINLOCK)]
    let lock = {
        let mut lock = lock;
        lock.magic = bindings::SPINLOCK_MAGIC;
        lock.owner_cpu = u32::MAX;
        lock.owner = usize::MAX as *mut crate::ffi::c_void;
        lock
    };
    // RAW_SPIN_DEP_MAP_INIT(): .name = #lockname, .wait_type_inner = LD_WAIT_SPIN; the key stays
    // NULL, so lockdep keys the lock by its static address.
    #[cfg(CONFIG_DEBUG_LOCK_ALLOC)]
    let lock = {
        let mut lock = lock;
        lock.dep_map.name = name.as_ptr().cast();
        lock.dep_map.wait_type_inner = bindings::lockdep_wait_type_LD_WAIT_SPIN as u8;
        lock
    };
    #[cfg(not(CONFIG_DEBUG_LOCK_ALLOC))]
    let _ = name;
    lock
}

impl<T> RawSpin<T> {
    /// An unlocked lock named `name` for lockdep (C `DEFINE_RAW_SPINLOCK(name)`) around `value`.
    pub const fn new(name: &'static CStr, value: T) -> Self {
        Self {
            lock: Opaque::new(unlocked(name)),
            value: UnsafeCell::new(value),
        }
    }

    #[inline(always)]
    fn raw(&self) -> &RawSpinLock {
        // SAFETY: The lock lives as long as self, at a stable address while borrowed, and new
        // initialized it.
        unsafe { RawSpinLock::from_raw(self.lock.get()) }
    }

    /// Takes the lock (C `raw_spin_lock()`); dropping the guard releases it
    /// (`raw_spin_unlock()`).
    ///
    /// As in C, take it only where an interrupt handler that takes it too cannot interrupt the
    /// holder on this CPU; otherwise use [`lock_irqsave`](Self::lock_irqsave).
    #[inline(always)]
    pub fn lock(&self) -> RawSpinGuard<'_, T> {
        RawSpinGuard {
            _lock: self.raw().lock(),
            value: &self.value,
        }
    }

    /// Takes the lock if it is free, without spinning (C `raw_spin_trylock()`). Returns `None`
    /// when another holder has it.
    #[inline(always)]
    pub fn try_lock(&self) -> Option<RawSpinGuard<'_, T>> {
        Some(RawSpinGuard {
            _lock: self.raw().try_lock()?,
            value: &self.value,
        })
    }

    /// Takes the lock with local interrupts disabled (C `raw_spin_lock_irq()`); dropping the
    /// guard releases it and enables them (`raw_spin_unlock_irq()`).
    ///
    /// As in C, call it only with interrupts enabled: the drop enables them whatever their
    /// state was before. Where they may be disabled, use [`lock_irqsave`](Self::lock_irqsave).
    /// With lockdep (`CONFIG_PROVE_LOCKING`), a call with interrupts disabled warns, as C
    /// `lockdep_assert_irqs_enabled()`.
    #[inline(always)]
    pub fn lock_irq(&self) -> RawSpinIrqOffGuard<'_, T> {
        RawSpinIrqOffGuard {
            _lock: self.raw().lock_irq(),
            value: &self.value,
        }
    }

    /// Takes the lock with local interrupts saved and disabled (C `raw_spin_lock_irqsave()`);
    /// dropping the guard releases it and restores them (`raw_spin_unlock_irqrestore()`).
    #[inline(always)]
    pub fn lock_irqsave(&self) -> RawSpinIrqGuard<'_, T> {
        RawSpinIrqGuard {
            _lock: self.raw().lock_irqsave(),
            value: &self.value,
        }
    }
}

macro_rules! guard {
    ($(#[$doc:meta])* $name:ident, $inner:ident) => {
        $(#[$doc])*
        #[must_use = "dropping the guard releases the lock at once"]
        pub struct $name<'a, T> {
            _lock: $inner<'a>,
            value: &'a UnsafeCell<T>,
        }

        impl<T> Deref for $name<'_, T> {
            type Target = T;

            #[inline(always)]
            fn deref(&self) -> &T {
                // SAFETY: The guard holds the lock that protects the value.
                unsafe { &*self.value.get() }
            }
        }

        impl<T> DerefMut for $name<'_, T> {
            #[inline(always)]
            fn deref_mut(&mut self) -> &mut T {
                // SAFETY: The guard holds the lock that protects the value, and the unique
                // borrow of the guard makes this the only reference.
                unsafe { &mut *self.value.get() }
            }
        }

        impl<T> crate::cpu::pinned::Sealed for $name<'_, T> {}

        /// A held raw spinlock keeps preemption disabled.
        impl<T> crate::cpu::Pinned for $name<'_, T> {}
    };
}

guard!(
    /// A [`RawSpin`] taken with [`RawSpin::lock`] or [`RawSpin::try_lock`].
    RawSpinGuard,
    CGuard
);

guard!(
    /// A [`RawSpin`] taken with [`RawSpin::lock_irq`].
    RawSpinIrqOffGuard,
    CIrqOffGuard
);

guard!(
    /// A [`RawSpin`] taken with [`RawSpin::lock_irqsave`].
    RawSpinIrqGuard,
    CIrqGuard
);

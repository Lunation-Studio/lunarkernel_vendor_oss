// SPDX-License-Identifier: GPL-2.0

//! The RCU write side: an RCU-protected pointer and the grace-period waits.

use crate::{
    bindings,
    cpu::Pinned,
    sync::rcu::Guard, //
};
use core::{
    marker::PhantomData,
    ptr,
    sync::atomic::{
        AtomicPtr,
        Ordering, //
    }, //
};

/// An RCU-protected pointer (C `T __rcu *`), null or pointing at a published `T`.
///
/// Readers borrow the value for as long as they hold an RCU read guard; the writer publishes a
/// new value or clears the pointer, then waits with [`synchronize`] before it treats the old
/// value as unused. Writers serialize among themselves (a lock, or a single writer thread).
///
/// ```ignore
/// // C: static struct cfg __rcu *cur;
/// //    rcu_assign_pointer(cur, &tables[1]);
/// //    rcu_read_lock(); c = rcu_dereference(cur); if (c) use(c); rcu_read_unlock();
/// //    RCU_INIT_POINTER(cur, NULL); synchronize_rcu();
/// static CUR: rcu::Ptr<Cfg> = rcu::Ptr::null();
///
/// CUR.publish(&TABLES[1]);
/// let guard = rcu::read_lock();
/// if let Some(cfg) = CUR.read(&guard) {
///     use_cfg(cfg);
/// }
/// drop(guard);
/// CUR.clear();
/// rcu::synchronize();
/// ```
pub struct Ptr<T: 'static> {
    ptr: AtomicPtr<T>,
    // Readers on any CPU get `&T`: `Ptr<T>` is `Send` and `Sync` only when `T` is `Sync`.
    _value: PhantomData<&'static T>,
}

// SAFETY: the only value that a constant expression can build is null (`Ptr::null`), and a
// pointer that reads as null is an empty Ptr that shares nothing.
unsafe impl<T: 'static> crate::cpu::Plain for Ptr<T> {}

impl<T: 'static> Ptr<T> {
    /// A null pointer, usable in a `static` (C `RCU_INITIALIZER(NULL)`).
    pub const fn null() -> Self {
        Self {
            ptr: AtomicPtr::new(ptr::null_mut()),
            _value: PhantomData,
        }
    }

    /// The published value, borrowed while `guard` is held (C `rcu_dereference()`).
    pub fn read<'a>(&self, _guard: &'a Guard) -> Option<&'a T> {
        self.load()
    }

    /// The published value, borrowed while preemption is off (C `rcu_dereference_sched()`).
    ///
    /// `pin` is any guard that holds preemption off ([`Pinned`]): a preemption-disabled
    /// region is an RCU read-side critical section, and [`synchronize`] waits for it as it
    /// waits for an [`rcu::Guard`](Guard).
    pub fn read_sched<'a>(&self, _pin: &'a impl Pinned) -> Option<&'a T> {
        self.load()
    }

    /// Publishes `value` (C `rcu_assign_pointer()`).
    ///
    /// A reader that sees the new pointer also sees every write made to `*value` before this
    /// call. Readers may still hold the previous value until [`synchronize`] returns.
    pub fn publish(&self, value: &'static T) {
        // Store-release, as smp_store_release() in rcu_assign_pointer(): the initialization
        // of *value happens before any reader that loads this pointer dereferences it.
        self.ptr
            .store(ptr::from_ref(value).cast_mut(), Ordering::Release);
    }

    /// Clears the pointer (C `RCU_INIT_POINTER(p, NULL)`); readers may still hold the previous
    /// value until [`synchronize`] returns.
    pub fn clear(&self) {
        // NULL publishes no data, so a relaxed store (WRITE_ONCE in C) is enough.
        self.ptr.store(ptr::null_mut(), Ordering::Relaxed);
    }

    /// Whether a value is published, without dereferencing it (C `rcu_access_pointer()`).
    pub fn is_null(&self) -> bool {
        self.ptr.load(Ordering::Relaxed).is_null()
    }

    fn load<'a>(&self) -> Option<&'a T> {
        // Acquire, not the READ_ONCE plus address dependency of C rcu_dereference(): Rust has
        // no consume ordering, so a relaxed load does not order the reads through the pointer
        // in the Rust memory model. On arm64 Acquire is LDAR, which is also what READ_ONCE
        // compiles to under CONFIG_LTO (asm/rwonce.h), where C does not trust the dependency.
        let value = self.ptr.load(Ordering::Acquire);
        // SAFETY: a non-null pointer came from publish(), so it points at a `&'static T`; the
        // acquire load pairs with the release store there, so its initialization is visible.
        // The caller's guard bounds the borrow, as RCU requires for values that a writer
        // stops using after synchronize().
        unsafe { value.as_ref() }
    }
}

/// Waits until every RCU read-side critical section that started before the call has ended
/// (C `synchronize_rcu()`).
///
/// This includes the sections of [`rcu::Guard`](Guard) and of preemption-disabled or
/// IRQ-disabled regions (`rcu_dereference_sched()` readers). It sleeps: call it in process
/// context, never while holding a guard, a spinlock or a preemption-disabled region.
pub fn synchronize() {
    // SAFETY: synchronize_rcu() takes no arguments; the caller is in process context.
    unsafe { bindings::synchronize_rcu() };
}

/// Waits until every pending RCU callback has run (C `rcu_barrier()`).
///
/// A module that queued callbacks with `call_rcu()` (from C) calls it before unloading. It
/// sleeps, as [`synchronize`] does.
pub fn barrier() {
    // SAFETY: rcu_barrier() takes no arguments; the caller is in process context.
    unsafe { bindings::rcu_barrier() };
}

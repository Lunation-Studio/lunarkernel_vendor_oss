// SPDX-License-Identifier: GPL-2.0

//! Synchronisation primitives.
//!
//! The kernel crate's reference counting and locks under lunar paths, plus what the `kernel`
//! crate of this branch does not have.

pub mod aref;
pub mod barrier;
mod completion;
mod global;
pub mod rcu;
pub mod read_once;

pub use global::{
    Global,
    GlobalGuard, //
};

mod static_mutex;

pub use static_mutex::{
    StaticMutex,
    StaticMutexGuard, //
};

pub use completion::Completion;

mod static_rwsem;

pub use static_rwsem::{
    RwsemGuard,
    StaticRwsem, //
};

mod static_spin;

pub use static_spin::StaticSpin;

mod irq_guard;
mod irq_spin;

pub use irq_guard::{
    IrqPreemptGuard,
    IrqSaveGuard, //
};
pub use irq_spin::IrqSaveSpinGuard;

pub use kernel::static_lock_class;
pub use kernel::sync::{
    global_lock,
    new_condvar,
    new_mutex,
    new_spinlock,
    Arc,
    ArcBorrow,
    CondVar,
    LockClassKey,
    LockedBy,
    Mutex,
    SpinLock,
    UniqueArc, //
};

/// The guard of a locked [`Mutex`]; dropping it unlocks the mutex.
pub type MutexGuard<'a, T> =
    kernel::sync::lock::Guard<'a, T, kernel::sync::lock::mutex::MutexBackend>;

/// The guard of a locked [`SpinLock`]; dropping it unlocks the spinlock.
pub type SpinLockGuard<'a, T> =
    kernel::sync::lock::Guard<'a, T, kernel::sync::lock::spinlock::SpinLockBackend>;

// SPDX-License-Identifier: GPL-2.0

//! Synchronisation primitives.
//!
//! The kernel crate's reference counting and locks under lunar paths, plus what the `kernel`
//! crate of this branch does not have.

pub mod aref;
pub mod atomic;
pub mod barrier;
mod bit_lock;
mod completion;

pub use crate::boxed::completion;

mod global;
pub mod rcu;
pub mod read_once;

pub use bit_lock::{
    BitLockClass,
    BitLockGuard, //
};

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

mod static_wait;

pub use static_wait::StaticWaitQueue;

mod raw_spin;

pub use raw_spin::{
    RawSpin,
    RawSpinGuard,
    RawSpinIrqGuard,
    RawSpinIrqOffGuard, //
};

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
mod wait_bit;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
pub use wait_bit::{
    wait_on_bit,
    wait_var_timeout,
    wake_up_bit,
    wake_up_var, //
};

mod irq_guard;
mod irq_spin;

pub use irq_guard::{
    IrqPreemptGuard,
    IrqSaveGuard,
    PreemptGuard, //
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

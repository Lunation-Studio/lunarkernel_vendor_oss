// SPDX-License-Identifier: GPL-2.0
//! r73 elevator, blkcg and intrusive request bridges.
#![allow(unsafe_code)]

mod cgroup;
mod layout;
mod oem;
mod request;
mod scheduler;

use core::{
    mem::{
        align_of,
        size_of, //
    },
    ptr::NonNull, //
};
use lunar::bindings;

pub(super) use cgroup::register_policy;
pub(super) use oem::Extension;
pub(super) use scheduler::{
    register_elevator,
    Ops, //
};

/// # Safety
/// The flags permit allocation in the current kernel context. The live `T` must be dropped
/// and freed exactly once using `free`, after all callback borrows have drained.
unsafe fn allocate<T>(value: T, flags: u32, node: i32) -> Option<NonNull<T>> {
    assert!(size_of::<T>() != 0 && align_of::<T>() <= bindings::PAGE_SIZE as usize);
    // SAFETY: the caller supplies the GFP context; kmalloc aligns this size for the given T.
    let raw = unsafe { bindings::block_zalloc(size_of::<T>(), flags, node) }.cast::<T>();
    let ptr = NonNull::new(raw)?;
    // SAFETY: the new allocation is aligned and exclusive and no client has seen it yet.
    unsafe { raw.write(value) };
    Some(ptr)
}

/// # Safety
/// This is the exclusively owned live allocation returned by `allocate`.
unsafe fn free<T>(ptr: NonNull<T>) {
    // SAFETY: the caller transfers the allocation and has drained all references to it.
    unsafe {
        ptr.as_ptr().drop_in_place();
        bindings::kfree(ptr.as_ptr().cast());
    }
}

struct Unlock(*mut bindings::raw_spinlock_t, usize);

impl Drop for Unlock {
    fn drop(&mut self) {
        // SAFETY: this stack-local guard holds the saved flags for this acquisition.
        unsafe { bindings::_raw_spin_unlock_irqrestore(self.0, self.1 as _) };
    }
}

/// # Safety
/// The lock is initialized, pinned and unlocked on this CPU; the closure must not sleep.
#[inline(always)]
unsafe fn with_lock<T>(lock: *mut bindings::raw_spinlock_t, f: impl FnOnce() -> T) -> T {
    // SAFETY: the caller retains the initialized lock through the closure and guard drop.
    let _guard = Unlock(lock, unsafe { bindings::_raw_spin_lock_irqsave(lock) }
        as usize);
    f()
}

#[inline]
fn now() -> u64 {
    // SAFETY: jiffies is the kernel's live unsigned-long counter; the C read is volatile.
    unsafe { core::ptr::addr_of!(bindings::jiffies).read_volatile() as u64 }
}

fn ms_to_ticks(value: u32) -> u64 {
    // SAFETY: the helper accepts all unsigned millisecond values.
    unsafe { bindings::__msecs_to_jiffies(value) as u64 }
}

fn ticks_to_ms(value: u64) -> u32 {
    // SAFETY: the helper accepts all unsigned tick values.
    unsafe { bindings::jiffies_to_msecs(value as _) }
}

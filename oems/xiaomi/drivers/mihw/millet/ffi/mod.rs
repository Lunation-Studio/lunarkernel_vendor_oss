// SPDX-License-Identifier: GPL-2.0
//! Native millet ABI and boundary operations shared by the seven objects.
#![allow(unsafe_code)]
#![expect(
    dead_code,
    reason = "the seven objects share this ABI and each uses only a part of it"
)]

mod abi;
pub(crate) mod binder_bindings;

pub(crate) use abi::*;

/// The kernel is android17-6.18: the private Binder field offsets differ from 6.12, and the
/// package hook takes only a request listener that the request retains.
pub(crate) const KERNEL_6_18: bool = binder_bindings::millet_kernel_abi_MILLET_ABI_KERNEL_6_18 != 0;

/// Follow the HyperOS 3 stock millet (aurora OS3.0.305.0, android14-6.1 stock kernel) instead of
/// the HyperOS 4 one (popsicle OS4.0.0.44, android16-6.12): fixed UID slot tables, the low async
/// space warning, the full reset on command 3, the one-shot table reset at hook registration, and
/// no one-shot UID listing in `millet_stat`.
///
/// This follows the kernel branch for now, because android17-6.18 kernels are only built for
/// HyperOS 3 firmware. Firmware with another OS on android17-6.18 needs a board-selected option.
pub(crate) const STOCK_OS3: bool = KERNEL_6_18;

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ptr::{
    self,
    NonNull, //
};
use kernel::task::Task as KernelTask;
use lunar::bindings;
use lunar::ffi::c_void;

extern "C" {
    static millet_debug: u32;
    static frozen_uid_min: u32;
    static millet_binder_switch: u8;
}

pub(crate) fn debug_value() -> u32 {
    // SAFETY: the dependent module links the core parameter; C performs a shared load.
    unsafe { bindings::shim_read_uint(ptr::addr_of!(millet_debug)) }
}

pub(crate) fn uid_min() -> u32 {
    // SAFETY: the dependent module links the core parameter; C performs a shared load.
    unsafe { bindings::shim_read_uint(ptr::addr_of!(frozen_uid_min)) }
}

pub(crate) fn binder_switch() -> u8 {
    // SAFETY: the core parameter remains live and is sampled as a byte, not a Rust bool.
    unsafe { ptr::addr_of!(millet_binder_switch).read_volatile() }
}

pub(crate) fn current() -> *mut Task {
    kernel::current!().as_ptr().cast()
}

/// Borrows a live task for the provided closure.
///
/// # Safety
/// The task must be non-null and retained for the whole closure.
pub(crate) unsafe fn with_task<T>(task: *mut Task, run: impl FnOnce(&KernelTask) -> T) -> T {
    // SAFETY: the caller pins task storage; Task wraps task_struct in an opaque shared view.
    run(unsafe { &*task.cast::<KernelTask>() })
}

/// # Safety
/// The task must remain live. The returned UID is in the initial user namespace.
pub(crate) unsafe fn uid(task: *mut Task) -> u32 {
    // SAFETY: the caller retains the task; Task::uid reads real credentials under RCU.
    unsafe { with_task(task, |task| task.uid().into_raw().val) }
}

/// # Safety
/// The task must remain live.
pub(crate) unsafe fn pid(task: *mut Task) -> i32 {
    // SAFETY: the caller retains the task and the helper performs READ_ONCE.
    unsafe { bindings::shim_read_int(ptr::addr_of!((*task.cast::<bindings::task_struct>()).pid)) }
}

/// # Safety
/// The task must remain live.
pub(crate) unsafe fn tgid(task: *mut Task) -> i32 {
    // SAFETY: the caller retains the task and the helper performs READ_ONCE.
    unsafe { bindings::shim_read_int(ptr::addr_of!((*task.cast::<bindings::task_struct>()).tgid)) }
}

/// # Safety
/// The task must be null or retained for the duration of this operation.
pub(crate) unsafe fn frozen(task: *mut Task) -> bool {
    // SAFETY: the caller retains the non-null task; the freezer predicate keeps stock's order.
    !task.is_null() && unsafe { with_task(task, lunar::task::freezer_state) }
}

/// # Safety
/// A non-null task's allocation must already be retained by the caller.
pub(crate) unsafe fn get(task: *mut Task) -> bool {
    // SAFETY: the caller prevents reclamation while C performs the inc-not-zero operation.
    !task.is_null() && unsafe { bindings::task_get_live(task.cast()) }
}

/// # Safety
/// The caller owns one reference and relinquishes it here.
pub(crate) unsafe fn put(task: *mut Task) {
    // SAFETY: this releases the reference identified by the caller.
    unsafe { bindings::put_task_struct(task.cast()) };
}

#[repr(transparent)]
pub(crate) struct IrqLock(UnsafeCell<u32>);

// SAFETY: The ARM64 r73 production raw spinlock is a four-byte qspinlock. Only the
// kernel's shared spinning primitives access the cell; zero is the unlocked initial state.
unsafe impl Sync for IrqLock {}

const _: () = {
    assert!(core::mem::size_of::<bindings::raw_spinlock_t>() == 4);
    assert!(core::mem::align_of::<bindings::raw_spinlock_t>() == 4);
};

impl IrqLock {
    pub(crate) const fn new() -> Self {
        Self(UnsafeCell::new(0))
    }

    pub(crate) fn lock(&self) -> IrqLockGuard<'_> {
        // SAFETY: this ABI-pinned lock is initialized, and the guard keeps its address stable.
        let flags = unsafe { bindings::_raw_spin_lock_irqsave(self.0.get().cast()) };
        IrqLockGuard(self, flags, PhantomData)
    }
}

pub(crate) struct IrqLockGuard<'a>(&'a IrqLock, lunar::ffi::c_ulong, PhantomData<*mut ()>);

impl Drop for IrqLockGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: the guard owns this CPU's matching acquisition and saved flags.
        unsafe { bindings::_raw_spin_unlock_irqrestore(self.0 .0.get().cast(), self.1) };
    }
}

pub(crate) struct SrcuRead(NonNull<bindings::srcu_struct>, i32, PhantomData<*mut ()>);

impl SrcuRead {
    /// # Safety
    /// The C `DEFINE_SRCU` domain must be initialized and remain live until drop.
    pub(crate) unsafe fn lock(domain: *mut bindings::srcu_struct) -> Self {
        // SAFETY: r73 production uses the underlying SRCU primitives without lockdep tracking;
        // the domain has permanent initialized storage and this guard is not transferable.
        unsafe {
            Self(
                NonNull::new_unchecked(domain),
                bindings::__srcu_read_lock(domain),
                PhantomData,
            )
        }
    }
}

impl Drop for SrcuRead {
    fn drop(&mut self) {
        // SAFETY: this is the original live domain and index, on the acquiring task.
        unsafe { bindings::__srcu_read_unlock(self.0.as_ptr(), self.1) };
    }
}

pub(crate) fn send_current(kind: i32, data: &mut Data) -> i32 {
    // SAFETY: current stays live throughout this synchronous dispatch; data is exclusive.
    unsafe { millet_sendmsg(kind, current(), data) }
}

pub(crate) struct SlotRegistration(i32);

impl SlotRegistration {
    /// # Safety
    /// Every non-null callback has the slot's C prototype and remains executable until Drop.
    pub(crate) unsafe fn new(
        kind: i32,
        recv: *mut c_void,
        send: *mut c_void,
        init: *mut c_void,
    ) -> kernel::prelude::Result<Self> {
        // SAFETY: callback lifetimes and type are guaranteed by the caller. If publication is
        // partial, remove precisely these callbacks and drain before returning the failure.
        unsafe {
            if register_millet_hook(kind, recv, send, init) < 0 {
                millet_remove_hooks(kind, recv, send, init);
                return Err(kernel::error::code::EPERM);
            }
            if init_millet_subsystem(kind) < 0 {
                unregister_millet_hook(kind);
                return Err(kernel::error::code::EPERM);
            }
        }
        Ok(Self(kind))
    }
}

impl Drop for SlotRegistration {
    fn drop(&mut self) {
        // SAFETY: this object uniquely owns the slot registration and drops outside its callbacks.
        unsafe { unregister_millet_hook(self.0) };
    }
}

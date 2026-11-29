// SPDX-License-Identifier: GPL-2.0
//! Borrowed workqueue hook objects and owned workqueue attributes.
use crate::bindings;
use core::{
    ops::Deref,
    ptr::NonNull, //
};
use kernel::{
    prelude::*,
    str::CStr,
    types::Opaque, //
};

/// A queue retained by the workqueue subsystem for the current hook.
#[repr(transparent)]
pub struct Workqueue(Opaque<bindings::workqueue_struct>);

impl Workqueue {
    /// Raw address for registered private-layout FFI; no field access is implied.
    pub fn as_ptr(&self) -> *mut bindings::workqueue_struct {
        self.0.get()
    }

    /// # Safety
    /// The pointer is aligned, non-NULL and live for the returned callback-local borrow.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::workqueue_struct) -> &'a Self {
        // SAFETY: the catalogue establishes liveness; Opaque is transparent.
        unsafe { &*ptr.cast() }
    }
}

/// A queue borrowed while alloc_and_link_pwqs holds wq_pool_mutex.
#[repr(transparent)]
pub struct LockedWorkqueue(Workqueue);

impl LockedWorkqueue {
    /// Obtains a shared view without transferring the pool lock.
    pub fn queue(&self) -> &Workqueue {
        &self.0
    }

    /// Applies temporary attributes under the caller's wq_pool_mutex, without reacquiring it.
    pub fn apply(&self, attrs: &Attrs) -> i32 {
        // SAFETY: only the catalogue constructs this lock token, for the duration of the hook;
        // apply_workqueue_attrs_locked copies attributes before returning.
        unsafe { bindings::apply_workqueue_attrs_locked(self.0.as_ptr(), attrs.ptr.as_ptr()) }
    }

    /// # Safety
    /// In addition to Workqueue's borrow contract, caller holds wq_pool_mutex for the borrow.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::workqueue_struct) -> &'a Self {
        // SAFETY: catalogue retains the queue and caller's pool lock through the callback.
        unsafe { &*ptr.cast() }
    }
}

/// Borrowed workqueue attributes. Shared accesses use C READ_ONCE.
#[repr(transparent)]
pub struct WorkqueueAttrs(Opaque<bindings::workqueue_attrs>);

impl WorkqueueAttrs {
    /// The pool's nice value, sampled without creating a field reference.
    pub fn nice(&self) -> i32 {
        // SAFETY: hook owns the attrs lifetime; C READ_ONCE permits concurrent shared access.
        unsafe { bindings::shim_read_int(core::ptr::addr_of!((*self.0.get()).nice)) }
    }

    /// # Safety
    /// Pointer is aligned, non-NULL, and live for this callback-local borrow.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::workqueue_attrs) -> &'a Self {
        // SAFETY: catalogue guarantees liveness; Opaque has the binding's layout.
        unsafe { &*ptr.cast() }
    }
}

/// Owned attrs; setters require an exclusive borrow and apply copies their values.
pub struct Attrs {
    ptr: NonNull<bindings::workqueue_attrs>,
}

impl Attrs {
    /// Allocates kernel workqueue attributes in process context.
    pub fn new() -> Result<Self> {
        // SAFETY: allocation has no preconditions and returns uniquely owned storage.
        let ptr = NonNull::new(unsafe { bindings::alloc_workqueue_attrs() }).ok_or(ENOMEM)?;
        Ok(Self { ptr })
    }

    /// Sets the nice value in unpublished, uniquely owned attributes.
    pub fn set_nice(&mut self, nice: i32) {
        // SAFETY: self owns these attributes and no apply operation retains their address.
        unsafe { (*self.ptr.as_ptr()).nice = nice };
    }
}

impl Deref for Attrs {
    type Target = WorkqueueAttrs;

    fn deref(&self) -> &Self::Target {
        // SAFETY: the owned allocation outlives the shared, opaque view.
        unsafe { WorkqueueAttrs::from_raw(self.ptr.as_ptr()) }
    }
}

impl Drop for Attrs {
    fn drop(&mut self) {
        // SAFETY: this is the unique attrs owner; apply operations copy, never retain it.
        unsafe { bindings::free_workqueue_attrs(self.ptr.as_ptr()) };
    }
}

/// An owned queue. Destruction drains every pending work item.
pub struct Queue {
    ptr: NonNull<bindings::workqueue_struct>,
}

// SAFETY: the kernel serializes queue operations; moving the handle never moves the queue.
unsafe impl Send for Queue {}

// SAFETY: queue_work and apply_workqueue_attrs provide their own kernel synchronization.
unsafe impl Sync for Queue {}

impl Queue {
    /// Allocates a bound reclaim workqueue with the legacy `create_workqueue` semantics.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub fn legacy_per_cpu(name: &'static CStr) -> Result<Self> {
        const MEM_RECLAIM: u32 = 1 << 3;
        const PER_CPU: u32 = 1 << 8;
        const LEGACY: u32 = 1 << 18;
        Self::new(name, MEM_RECLAIM | PER_CPU | LEGACY, 1)
    }

    /// Allocates a named workqueue. The name is a printf argument, never a format string.
    pub fn new(name: &'static CStr, flags: u32, max_active: i32) -> Result<Self> {
        // SAFETY: fixed format and matching terminated string; returned queue is uniquely owned.
        let ptr = NonNull::new(unsafe {
            bindings::alloc_workqueue(
                kernel::c_str!("%s").as_char_ptr(),
                flags,
                max_active,
                name.as_char_ptr(),
            )
        })
        .ok_or(ENOMEM)?;
        Ok(Self { ptr })
    }

    /// Applies attrs, with the kernel obtaining its own pool lock.
    pub fn apply(&self, attrs: &Attrs) -> i32 {
        // SAFETY: both allocations remain live; the kernel copies attrs and serializes the queue.
        unsafe { bindings::apply_workqueue_attrs(self.ptr.as_ptr(), attrs.ptr.as_ptr()) }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        // SAFETY: unique owner; destroy_workqueue drains all its work before freeing storage.
        unsafe { bindings::destroy_workqueue(self.ptr.as_ptr()) };
    }
}

/// A block hardware context, retained by blk-mq until its run work has been cancelled.
#[repr(transparent)]
pub struct HardwareContext(Opaque<bindings::blk_mq_hw_ctx>);

impl HardwareContext {
    /// Queues the existing run_work; no new work object or borrowed Rust data is installed.
    pub fn queue_run(&self, queue: &Workqueue) -> bool {
        // SAFETY: blk-mq cancels this embedded work before freeing its containing hctx.
        queue.enqueue(unsafe { core::ptr::addr_of_mut!((*self.0.get()).run_work.work) })
    }

    /// # Safety
    /// Pointer is live for the callback, and blk-mq retains/cancels the embedded work.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::blk_mq_hw_ctx) -> &'a Self {
        // SAFETY: catalogue supplies this live subsystem-owned object.
        unsafe { &*ptr.cast() }
    }
}

/// A block queue, retained by the block subsystem until requeue_work is cancelled.
#[repr(transparent)]
pub struct RequestQueue(Opaque<bindings::request_queue>);

impl RequestQueue {
    /// Queues the queue's existing requeue work on an owned destination queue.
    pub fn queue_requeue(&self, queue: &Workqueue) -> bool {
        // SAFETY: block teardown cancels the embedded work before freeing the request queue.
        queue.enqueue(unsafe { core::ptr::addr_of_mut!((*self.0.get()).requeue_work.work) })
    }

    /// # Safety
    /// Pointer is live for the callback, and block teardown retains/cancels its work.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::request_queue) -> &'a Self {
        // SAFETY: catalogue supplies the live block object.
        unsafe { &*ptr.cast() }
    }
}

// SAFETY: attrs owns an unaliased allocation; setters require &mut and applications only copy it.
unsafe impl Send for Attrs {}

// SAFETY: shared access only reads attrs, with setters excluded by the mutable borrow.
unsafe impl Sync for Attrs {}

impl Deref for Queue {
    type Target = Workqueue;

    fn deref(&self) -> &Workqueue {
        // SAFETY: the owned queue remains live throughout this shared opaque borrow.
        unsafe { Workqueue::from_raw(self.ptr.as_ptr()) }
    }
}

impl Workqueue {
    /// Applies attrs while the kernel acquires its own workqueue lock.
    pub fn apply(&self, attrs: &Attrs) -> i32 {
        // SAFETY: both objects are live; C copies attrs before returning and obtains its own locks.
        unsafe { bindings::apply_workqueue_attrs(self.as_ptr(), attrs.ptr.as_ptr()) }
    }

    fn enqueue(&self, work: *mut bindings::work_struct) -> bool {
        // SAFETY: private block-object callers retain and cancel their embedded work before
        // teardown; the destination queue is retained by its owned or permanent borrow.
        unsafe {
            bindings::queue_work_on(
                bindings::wq_misc_consts_WORK_CPU_UNBOUND as i32,
                self.as_ptr(),
                work,
            )
        }
    }
}

/// A queue published only once, after irreversible hooks have pinned its owner.
/// Publishing consumes ownership permanently; no reader can race queue destruction.
pub struct QueueSlot(core::sync::atomic::AtomicPtr<bindings::workqueue_struct>);

impl QueueSlot {
    /// Declares an empty slot, before hook registration.
    pub const fn new() -> Self {
        Self(core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()))
    }

    /// Retains this queue forever, or returns EBUSY and drops the unpublished queue.
    pub fn publish(&self, queue: Queue) -> Result {
        use core::sync::atomic::Ordering;
        self.0
            .compare_exchange(
                core::ptr::null_mut(),
                queue.ptr.as_ptr(),
                Ordering::Release,
                Ordering::Relaxed,
            )
            .map_err(|_| EBUSY)?;
        core::mem::forget(queue);
        Ok(())
    }

    /// Borrows the immortal queue, without locking or allocation in hook context.
    pub fn get(&self) -> Option<&Workqueue> {
        let ptr = self.0.load(core::sync::atomic::Ordering::Acquire);
        if ptr.is_null() {
            None
        } else {
            // SAFETY: publish permanently retained the queue before the Release store.
            Some(unsafe { Workqueue::from_raw(ptr) })
        }
    }
}

impl Queue {
    /// Queues an owned closure. Destruction drains it; allocation failure submits nothing.
    pub fn spawn<F: FnOnce() + Send + 'static>(
        &self,
        flags: crate::alloc::Flags,
        run: F,
    ) -> Result {
        // SAFETY: this queue remains live through submission; kernel work owns the closure,
        // and our Drop drains the queue before freeing it.
        let queue = unsafe { kernel::workqueue::Queue::from_raw(self.ptr.as_ptr()) };
        queue.try_spawn(flags, run).map_err(|_| ENOMEM)
    }
}

/// Work that may rearm itself using its callback-local context. Callbacks may sleep.
pub trait DelayedWorkFn: Send + Sync + 'static {
    /// Runs once for each successful submission; rearming does not allocate.
    fn run(&self, context: &WorkContext<'_>);
}

#[repr(C)]
struct DelayedData<T: DelayedWorkFn> {
    work: Opaque<bindings::delayed_work>,
    queue: Option<Queue>,
    data: T,
}

/// A pinned delayed-work allocation and, optionally, its private owned queue.
/// Drop cancels synchronously before releasing callback data and the queue. Do not drop it
/// from its own callback or while holding a lock needed by the callback. Stop publishing the
/// handle before dropping it; callback rearming is covered by cancel_delayed_work_sync.
pub struct DelayedWork<T: DelayedWorkFn>(KBox<DelayedData<T>>);

// SAFETY: the KBox allocation is stable, T is Send+Sync, and queueing/cancellation is synchronized.
unsafe impl<T: DelayedWorkFn> Send for DelayedWork<T> {}

// SAFETY: only the kernel's thread-safe queue/cancel APIs mutate the opaque work storage.
unsafe impl<T: DelayedWorkFn> Sync for DelayedWork<T> {}

/// A borrow valid only inside one work callback, retaining its work and destination queue.
pub struct WorkContext<'a> {
    work: *mut bindings::delayed_work,
    queue: *mut bindings::workqueue_struct,
    _lifetime: core::marker::PhantomData<&'a core::cell::Cell<()>>,
}

impl WorkContext<'_> {
    /// Whether this item has been queued again while the callback is running.
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub fn is_pending(&self) -> bool {
        // SAFETY: the callback retains an initialized delayed_work whose first field is work.
        let busy = unsafe { bindings::work_busy(self.work.cast()) };
        busy & bindings::wq_misc_consts_WORK_BUSY_PENDING != 0
    }

    /// Queues another invocation after `delay` jiffies, including zero for immediate work.
    pub fn schedule(&self, delay: crate::ffi::c_ulong) -> bool {
        // SAFETY: the callback/owner retains both addresses, and cancellation synchronizes rearm.
        unsafe { bindings::delayed_queue(self.queue, self.work, delay) }
    }
}

impl<T: DelayedWorkFn> DelayedWork<T> {
    /// Allocates unqueued work; None uses system_wq. Initialization never invokes the callback.
    pub fn new(data: T, queue: Option<Queue>) -> Result<Self> {
        let item = KBox::new(
            DelayedData {
                work: Opaque::uninit(),
                queue,
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: the allocation has reached its permanent address; callback's signature is
        // work_func_t and the first work_struct is also the first field of delayed_work.
        // Pass the exact kernel timer callback: the workqueue core checks its identity.
        unsafe {
            bindings::delayed_init(
                item.work.get(),
                Some(delayed_run::<T>),
                Some(bindings::delayed_work_timer_fn),
            )
        };
        Ok(Self(item))
    }

    /// Submits this item, returning false if it was already queued.
    pub fn schedule(&self, delay: crate::ffi::c_ulong) -> bool {
        self.context().schedule(delay)
    }

    /// Arms or moves this item to `delay` jiffies from now, returning whether it was pending.
    #[cfg(any(CONFIG_LUNAR_RUST_DEVICE_IO, CONFIG_LUNAR_RUST_NETWORK))]
    pub fn reschedule(&self, delay: crate::ffi::c_ulong) -> bool {
        let context = self.context();
        // SAFETY: this owner retains both the initialized work item and its optional queue.
        unsafe {
            let queue = if context.queue.is_null() {
                bindings::system_wq
            } else {
                context.queue
            };
            bindings::mod_delayed_work_on(
                bindings::wq_misc_consts_WORK_CPU_UNBOUND as i32,
                queue,
                context.work,
                delay,
            )
        }
    }

    fn context(&self) -> WorkContext<'_> {
        WorkContext {
            work: self.0.work.get(),
            queue: self
                .0
                .queue
                .as_ref()
                .map_or(core::ptr::null_mut(), |q| q.ptr.as_ptr()),
            _lifetime: core::marker::PhantomData,
        }
    }
}

impl<T: DelayedWorkFn> Drop for DelayedWork<T> {
    fn drop(&mut self) {
        // SAFETY: unique owner; the allocation/data/queue are retained until cancellation drains.
        unsafe { bindings::cancel_delayed_work_sync(self.0.work.get()) };
    }
}

/// # Safety
/// work is the first work_struct in this live, pinned DelayedData<T> allocation.
unsafe extern "C" fn delayed_run<T: DelayedWorkFn>(work: *mut bindings::work_struct) {
    // SAFETY: INIT_DELAYED_WORK installed this monomorphization; Drop waits for this borrow.
    let item = unsafe { &*work.cast::<DelayedData<T>>() };
    let context = WorkContext {
        work: item.work.get(),
        queue: item
            .queue
            .as_ref()
            .map_or(core::ptr::null_mut(), |q| q.ptr.as_ptr()),
        _lifetime: core::marker::PhantomData,
    };
    item.data.run(&context);
}

impl Queue {
    /// Allocates an ordered queue with the C API's WQ_UNBOUND/__WQ_ORDERED semantics.
    pub fn ordered(name: &crate::prelude::CStr, flags: u32) -> Result<Self> {
        // SAFETY: C treats name as a format argument and copies it; returned queue is owned.
        let ptr = NonNull::new(unsafe { bindings::ordered_queue(name.as_char_ptr(), flags) })
            .ok_or(ENOMEM)?;
        Ok(Self { ptr })
    }
}

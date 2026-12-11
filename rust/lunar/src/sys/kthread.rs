// SPDX-License-Identifier: GPL-2.0

//! Kernel threads.
//!
//! Self-written: neither the `kernel` crate of this branch nor mainline has a kthread abstraction.
//! A [`KThread`] starts a kernel thread that runs [`ThreadFn::run`] on its data and stops it
//! (`kthread_stop()`) when dropped; the data lives until the thread has returned.
//!
//! ```ignore
//! use core::sync::atomic::{AtomicBool, Ordering};
//! use lunar::kthread::{self, KThread, ThreadFn};
//!
//! struct Daemon {
//!     work: AtomicBool,
//! }
//!
//! impl ThreadFn for Daemon {
//!     fn run(&self, ctx: &kthread::Context) -> i32 {
//!         ctx.set_freezable();
//!         loop {
//!             ctx.wait_freezable(|| self.work.load(Ordering::Acquire));
//!             if ctx.should_stop() {
//!                 return 0;
//!             }
//!             self.work.store(false, Ordering::Relaxed);
//!             // ...
//!         }
//!     }
//! }
//!
//! static DAEMON: Daemon = Daemon { work: AtomicBool::new(false) };
//!
//! let thread = KThread::new_static(c"my_daemon", &DAEMON)?;
//! DAEMON.work.store(true, Ordering::Release);
//! thread.wake_up();
//! ```

use crate::bindings;
use crate::ffi::{
    c_int,
    c_void, //
};
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    mem::ManuallyDrop,
    ptr::NonNull, //
};
use kernel::{
    alloc::Flags,
    error::from_err_ptr,
    prelude::*, //
};

#[path = "kthread_worker.rs"]
pub mod worker;

/// The body of a kernel thread.
pub trait ThreadFn: Send + Sync + 'static {
    /// Runs in the new thread. It should return once [`Context::should_stop`] is true: dropping
    /// the [`KThread`] waits for that. The return value is what [`KThread::stop`] gives back.
    fn run(&self, ctx: &Context) -> i32;
}

/// Proof that the code runs in a thread started by [`KThread`], handed to [`ThreadFn::run`].
///
/// `kthread_should_stop()` and friends read the `struct kthread` of the current task, which only
/// such a thread has (elsewhere they WARN and dereference a null pointer), so they are methods of
/// this token instead of free functions. It cannot be made, sent or kept outside `run`.
pub struct Context {
    /// Neither `Send` nor `Sync`, so it stays on the thread it was made for.
    _not_send: PhantomData<*mut ()>,
}

enum Storage<T: 'static> {
    Owned(Pin<KBox<T>>),
    Static(&'static T),
}

impl<T> Storage<T> {
    fn as_ptr(&self) -> *const T {
        match self {
            Storage::Owned(data) => &**data,
            Storage::Static(data) => *data,
        }
    }
}

/// A running kernel thread with its data.
///
/// Dropping it (or [`KThread::stop`]) sets the thread's stop flag, wakes it, waits until
/// [`ThreadFn::run`] has returned and then drops the data. A thread stopped before it got to run
/// never calls [`ThreadFn::run`] at all (`kthread()` checks the stop flag first), so cleanup that
/// must always happen belongs after the stop, not at the end of `run`. The thread holds no
/// reference that keeps the module loaded, so a module must drop its `KThread`s in its exit path
/// (a field of the module struct does that).
pub struct KThread<T: ThreadFn> {
    task: NonNull<bindings::task_struct>,
    data: Storage<T>,
}

// SAFETY: `task` is a counted reference to a task, which any thread may use and put; the data is
// `Send + Sync`.
unsafe impl<T: ThreadFn> Send for KThread<T> {}

// SAFETY: as above; the methods taking `&self` only read the task or wake it.
unsafe impl<T: ThreadFn> Sync for KThread<T> {}

impl<T: ThreadFn> KThread<T> {
    /// Allocates the data and starts a thread named `name` on it.
    pub fn new(name: &CStr, data: T, flags: Flags) -> Result<Self> {
        Self::start(name, Storage::Owned(KBox::pin(data, flags)?))
    }

    /// Starts a thread named `name` on static data.
    pub fn new_static(name: &CStr, data: &'static T) -> Result<Self> {
        Self::start(name, Storage::Static(data))
    }

    fn start(name: &CStr, data: Storage<T>) -> Result<Self> {
        // SAFETY: `trampoline::<T>` reads its argument as `*const T`; the data is pinned or
        // static and is owned by the returned `KThread`, whose `Drop` stops the thread before
        // the data goes away. The thread can start before this returns because the data has
        // a stable address. `kthread_create_on_node()` copies `name`.
        let task = from_err_ptr(unsafe {
            bindings::shim_kthread_run_get(
                Some(trampoline::<T>),
                data.as_ptr().cast_mut().cast(),
                name.as_ptr().cast(),
            )
        })?;
        Ok(Self {
            task: NonNull::new(task).ok_or(ENOMEM)?,
            data,
        })
    }

    /// The thread's PID (`task->pid`).
    pub fn pid(&self) -> i32 {
        // SAFETY: `task` is a counted reference; `pid` does not change after creation.
        unsafe { (*self.task.as_ptr()).pid }
    }

    /// Wakes the thread (`wake_up_process()`); true if it was sleeping.
    pub fn wake_up(&self) -> bool {
        // SAFETY: `task` is a counted reference.
        unsafe { bindings::wake_up_process(self.task.as_ptr()) != 0 }
    }

    /// Takes an independent counted wake handle, suitable for storage in a Global slot.
    ///
    /// The handle keeps task_struct alive after stop; it does not retain the thread data
    /// or keep a stopped thread running. Wake handles must be cleared during module teardown.
    pub fn waker(&self) -> Waker {
        // SAFETY: this thread already holds a task reference; this adds the handle's reference.
        unsafe { bindings::get_task_struct(self.task.as_ptr()) };
        Waker(self.task)
    }

    /// The thread's `task_struct`, for C code. It stays valid while `self` exists.
    pub fn as_ptr(&self) -> *mut bindings::task_struct {
        self.task.as_ptr()
    }

    /// Sets FIFO policy and its in-kernel realtime priority on this thread.
    pub fn set_fifo(&self, priority: i32) -> Result {
        let param = bindings::sched_param {
            sched_priority: priority,
        };
        // SAFETY: The task reference is held and the scheduler borrows the parameter for the call.
        kernel::error::to_result(unsafe {
            bindings::sched_setscheduler_nocheck(
                self.task.as_ptr(),
                bindings::SCHED_FIFO as _,
                &param,
            )
        })
    }

    /// Stops the thread, waits for it to exit, drops the data and gives back what
    /// [`ThreadFn::run`] returned (`-EINTR` when it was stopped before `run` started).
    pub fn stop(self) -> i32 {
        let this = ManuallyDrop::new(self);
        // SAFETY: `task` is the counted reference `start` took; it is not used afterwards.
        let ret = unsafe { bindings::kthread_stop_put(this.task.as_ptr()) };
        // SAFETY: `this` is never used or dropped again, so the data is moved out once; the
        // thread has returned, so nothing refers to it any more.
        drop(unsafe { core::ptr::read(&this.data) });
        ret
    }
}

impl<T: ThreadFn> Drop for KThread<T> {
    fn drop(&mut self) {
        // SAFETY: `task` is the counted reference `start` took. `kthread_stop_put()` returns
        // after the thread function has returned, so the data (dropped after this) is unused.
        unsafe { bindings::kthread_stop_put(self.task.as_ptr()) };
    }
}

/// The C entry point of every thread: the `threadfn` of `kthread_create_on_node()`.
///
/// # Safety
/// `data` points to the T retained by KThread until this callback returns and stop completes.
unsafe extern "C" fn trampoline<T: ThreadFn>(data: *mut c_void) -> c_int {
    // SAFETY: `start` passes a pointer to a `T` that stays valid until the thread has returned.
    let data = unsafe { &*data.cast::<T>() };
    let ctx = Context {
        _not_send: PhantomData,
    };
    data.run(&ctx)
}

impl Context {
    /// Enables or clears `PF_MEMALLOC | PF_KSWAPD` on this kthread only.
    ///
    /// Call from its reclaim scope; clear the flags before returning from `ThreadFn::run`.
    /// No caller-held lock is required. This token cannot be sent to another task.
    pub fn set_reclaim_flags(&self, on: bool) {
        // SAFETY: Context exists only on a lunar kthread; the helper changes current only.
        unsafe { bindings::shim_set_reclaim_flags(on) };
    }

    /// Whether this thread has been asked to stop (`kthread_should_stop()`).
    pub fn should_stop(&self) -> bool {
        // SAFETY: the current task is a thread started by `KThread` (`self` exists only there).
        unsafe { bindings::kthread_should_stop() }
    }

    /// Makes this thread freezable (`set_freezable()`); false if freezing has already started.
    pub fn set_freezable(&self) -> bool {
        // SAFETY: only changes flags of the current task.
        unsafe { bindings::set_freezable() }
    }

    /// Sleeps until `cond()` or [`Context::should_stop`] is true: `wait_event_freezable()`
    /// without a wait queue.
    ///
    /// The sleep is interruptible and freezable (`TASK_INTERRUPTIBLE | TASK_FREEZABLE`). Whoever
    /// makes `cond()` true must then wake the thread with [`KThread::wake_up`]; the store that
    /// makes `cond()` true must happen before that call (`wake_up_process()` orders it), and
    /// `cond()` must read it with at least acquire ordering if more data comes with it. A kernel
    /// thread ignores signals, so only those two conditions end the wait (or a spurious wakeup,
    /// after which `cond()` is checked again).
    pub fn wait_freezable(&self, mut cond: impl FnMut() -> bool) {
        loop {
            // SAFETY: changes the state of the current task; `set_current_state()` orders this
            // store before the reads in `cond()`, which pairs with the barrier in
            // `wake_up_process()`.
            unsafe {
                bindings::shim_set_current_state(
                    bindings::TASK_INTERRUPTIBLE | bindings::TASK_FREEZABLE,
                )
            };
            if cond() || self.should_stop() {
                break;
            }
            // SAFETY: plain sleep of the current task in the state set above.
            unsafe { bindings::schedule() };
        }
        // SAFETY: as above.
        unsafe { bindings::shim_set_current_state(bindings::TASK_RUNNING) };
    }
}

// Keep new impl blocks after the original impls to preserve existing Rust export names.
/// A counted task reference exposing only wake_up_process, with no access to thread data.
pub struct Waker(NonNull<bindings::task_struct>);

// SAFETY: the task is counted and wake_up_process/put_task_struct are thread-safe.
unsafe impl Send for Waker {}

// SAFETY: only the scheduler's thread-safe wake operation is exposed through shared references.
unsafe impl Sync for Waker {}

impl Waker {
    /// Wakes the task; true if it was sleeping. Safe even after the thread has stopped.
    pub fn wake_up(&self) -> bool {
        // SAFETY: this handle retains task_struct throughout the synchronous scheduler call.
        unsafe { bindings::wake_up_process(self.0.as_ptr()) != 0 }
    }
}

impl Clone for Waker {
    fn clone(&self) -> Self {
        // SAFETY: this handle holds a live task reference; add the cloned reference.
        unsafe { bindings::get_task_struct(self.0.as_ptr()) };
        Self(self.0)
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        // SAFETY: this handle owns exactly the reference released here.
        unsafe { bindings::put_task_struct(self.0.as_ptr()) };
    }
}

impl<T: ThreadFn> KThread<T> {
    /// The thread's task, for its nice value and other task queries.
    ///
    /// ```ignore
    /// // C: set_user_nice(tsk, 15);
    /// thread.task().set_user_nice(15);
    /// ```
    pub fn task(&self) -> &crate::task::Task {
        // SAFETY: `task` is a counted reference that lives as long as `self`.
        unsafe { crate::task::Task::from_raw(self.task.as_ptr()) }
    }
}

impl Context {
    /// Enters the refrigerator if a freeze is pending for this thread (C `try_to_freeze()`):
    /// true if it was frozen and has now thawed. May sleep.
    ///
    /// Only a thread made freezable with [`set_freezable`](Self::set_freezable) is frozen.
    pub fn try_to_freeze(&self) -> bool {
        // SAFETY: changes only the current task, in process context.
        unsafe { bindings::shim_try_to_freeze() }
    }

    /// Sleeps for up to `timeout` jiffies: C `set_current_state(TASK_INTERRUPTIBLE);
    /// schedule_timeout(timeout)`. Returns the jiffies left when woken early, else 0.
    ///
    /// The sleep is interruptible but not freezable: a freeze waits until the thread wakes and
    /// calls [`try_to_freeze`](Self::try_to_freeze). Any [`KThread::wake_up`] or
    /// [`Waker::wake_up`] ends it early, as does a stop. A timeout above `LONG_MAX` sleeps
    /// without a bound (C `MAX_SCHEDULE_TIMEOUT`) instead of failing.
    pub fn sleep(&self, timeout: crate::time::Jiffies) -> crate::time::Jiffies {
        let timeout = crate::ffi::c_long::try_from(timeout).unwrap_or(crate::ffi::c_long::MAX);
        // SAFETY: changes the state of the current task, then sleeps in it; a wake sets it
        // running again.
        let left = unsafe {
            bindings::shim_set_current_state(bindings::TASK_INTERRUPTIBLE);
            bindings::schedule_timeout(timeout)
        };
        left.max(0) as crate::time::Jiffies
    }
}

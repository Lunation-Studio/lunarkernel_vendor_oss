// SPDX-License-Identifier: GPL-2.0

//! Extension areas: per-task, per-process and per-CPU state of LunarKernel features.
//!
//! A feature declares in its `manifest.toml` how many bytes it needs:
//!
//! ```toml
//! [ext]
//! task = {
//!   size = 16,
//!   align = 8,
//! }
//! ```
//!
//! The build lays the declared areas out after the stock objects (`task_struct` past the vendor
//! area, `signal_struct` past its end, a per-CPU block for run queues) and generates the offsets
//! into [`layout`]. A feature then binds one type to each of its areas:
//!
//! ```ignore
//! lunar::core::ext::task_ext! {
//!     /// Per-task state of this feature.
//!     pub struct TaskState {
//!         pub wakeups: AtomicU64,
//!     }
//! }
//!
//! TaskState::of(task).wakeups.fetch_add(1, Ordering::Relaxed);
//! ```
//!
//! The C equivalent is `lunar_task_ext(p, struct task_state)->wakeups` from `<lunar/ext.h>`.
//!
//! Rules that the macros enforce:
//!
//! - A feature reaches only its own area: the build passes the feature's identity to the
//!   compiler, and the macros fail to compile in a feature that declared no such area.
//! - Fields are [`ExtField`] types (atomics and arrays of them), so all-zero memory is a valid
//!   value, the type is `Sync`, and nothing needs dropping. A task area may also start with one
//!   [`Owned`] field, which is not an `ExtField`: no other area, field or array can hold one, and
//!   a structure with one cannot be nested in another area. Every area starts zeroed: at fork for
//!   new objects; for a module, also in every live task, process and CPU before its init and after
//!   its exit, so a reloaded module starts from zero too. Tasks that were already reaped but are
//!   still referenced may keep the values of an earlier load of the module.
//! - The type must fit the declared size and alignment; this is checked at compile time.
//!
//! Lifetimes: a task area lives as long as the task, a process area as long as the task's
//! `signal_struct` (until the last reference to the task is dropped), a CPU area forever. The
//! accessors borrow the task, so the returned reference cannot outlive it.
//!
//! A task area can also own one heap value per task, declared as the first field with `owned`
//! (see [`task_ext!`]): `S::owned(&task)` borrows it, `S::get_or_publish(&task, flags, || init)`
//! allocates, initializes and publishes it the first time, and the feature's final-free path takes
//! it back with `S::take_final`. The C equivalent is a pointer member of the area:
//!
//! ```c
//! struct qi_area { struct qi *owner; };
//!
//! qi = smp_load_acquire(&lunar_task_ext(p, struct qi_area)->owner);
//! if (!qi) {
//!         new = kzalloc(sizeof(*new), GFP_ATOMIC);
//!         if (!new)
//!                 return -ENOMEM;
//!         qi_init(new);
//!         qi = cmpxchg_release(&lunar_task_ext(p, struct qi_area)->owner, NULL, new);
//!         if (qi)
//!                 kfree(new);    /* another CPU won */
//!         else
//!                 qi = new;
//! }
//! ```

use crate::{
    bindings,
    task::Task, //
};
use core::sync::atomic::{
    AtomicBool,
    AtomicI16,
    AtomicI32,
    AtomicI64,
    AtomicI8,
    AtomicIsize,
    AtomicU16,
    AtomicU32,
    AtomicU64,
    AtomicU8,
    AtomicUsize, //
};

/// The layout of this build, generated from the `[ext]` sections of the selected features.
#[expect(missing_docs, reason = "generated constants named after the manifest")]
#[path = "ext_layout.rs"]
pub mod layout;

#[path = "ext_owned.rs"]
mod owned;

pub use owned::Owned;

/// Where one feature's area sits inside the extension area of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Offset from the start of the object's extension area.
    pub off: usize,
    /// Declared size in bytes.
    pub size: usize,
    /// Declared alignment in bytes.
    pub align: usize,
}

impl Slot {
    /// Describes an area; used by the generated layout.
    pub const fn new(off: usize, size: usize, align: usize) -> Self {
        Self { off, size, align }
    }

    /// Whether a type of `size` and `align` bytes fits this area.
    pub const fn fits(&self, size: usize, align: usize) -> bool {
        size <= self.size && align <= self.align
    }
}

/// A type that may live in an extension area.
///
/// # Safety
///
/// All-zero bytes must be a valid value of the type, the type must be safe to share between
/// CPUs (`Sync`), and it must have no drop glue: areas are zeroed and reused without running
/// destructors. Implemented for the atomic types and arrays of them; the extension macros
/// implement it for the structures they define after checking every field.
pub unsafe trait ExtField: Sync {}

macro_rules! ext_field {
    ($($t:ty),* $(,)?) => {
        $(
            // SAFETY: atomics of integers and bool are valid when zero, `Sync`, and have no drop
            // glue.
            unsafe impl ExtField for $t {}
        )*
    };
}

ext_field!(
    AtomicBool,
    AtomicI8,
    AtomicI16,
    AtomicI32,
    AtomicI64,
    AtomicIsize,
    AtomicU8,
    AtomicU16,
    AtomicU32,
    AtomicU64,
    AtomicUsize,
);

// SAFETY: an array of zero-valid, `Sync`, drop-free elements is zero-valid, `Sync` and drop-free.
unsafe impl<T: ExtField, const N: usize> ExtField for [T; N] {}

/// Fails to compile unless every type it is called with is an [`ExtField`].
#[doc(hidden)]
pub const fn assert_field<T: ExtField>() {}

/// Fails to compile unless the type of an `owned` field can be shared and dropped on any CPU.
#[doc(hidden)]
pub const fn assert_owned<T: Send + Sync + 'static>() {}

/// Returns `slot` when a type of `size` and `align` bytes fits; fails const evaluation otherwise.
#[doc(hidden)]
pub const fn checked(slot: Option<Slot>, size: usize, align: usize) -> Slot {
    match slot {
        Some(slot) if slot.fits(size, align) => slot,
        Some(_) => {
            panic!("the type is larger or more aligned than [ext] in manifest.toml declares")
        }
        None => panic!("this feature declares no such area in the [ext] section of manifest.toml"),
    }
}

/// Start of the task extension area of `task`.
///
/// # Safety
///
/// `task` must point to a live task.
#[doc(hidden)]
#[inline]
pub unsafe fn task_base(task: *const bindings::task_struct) -> *mut u8 {
    // SAFETY: the caller guarantees a live task; the C side handles `init_task`.
    unsafe { bindings::lunar_ext_task_area(task) }.cast()
}

/// Start of the process extension area of `sig`.
///
/// # Safety
///
/// `sig` must point to a live `signal_struct`.
#[doc(hidden)]
#[inline]
pub unsafe fn signal_base(sig: *const bindings::signal_struct) -> *mut u8 {
    // SAFETY: the caller guarantees a live signal_struct; the C side handles `init_signals`.
    unsafe { bindings::lunar_ext_signal_area(sig) }.cast()
}

/// Start of the process extension area of `task`'s process.
#[doc(hidden)]
#[inline]
pub fn task_signal_base(task: &Task) -> *mut u8 {
    // SAFETY: `task` is borrowed, so it is live and its `signal` pointer stays valid until the
    // last reference to the task is dropped.
    unsafe { bindings::lunar_ext_task_signal_area(task.as_ptr()) }.cast()
}

/// Start of the run-queue extension area of `cpu`, or null for a CPU that does not exist.
#[doc(hidden)]
#[inline]
pub fn rq_base(cpu: u32) -> *mut u8 {
    // SAFETY: the C side checks `cpu` against `nr_cpu_ids` and returns static per-CPU memory.
    unsafe { bindings::lunar_ext_rq_area(cpu) }.cast()
}

/// Defines this feature's per-task state, stored in the task's extension area.
///
/// The structure gets `of(&Task) -> &Self` and `of_current(&Current) -> &Self`. Optional
/// callbacks run on the same object in every task (built-in features only):
///
/// - `fork: fn(child: &Self, parent: &Self, clone_flags: u64)` after the child's task structure
///   is copied (its area is zero; `parent` is the forking task),
/// - `exec: fn(this: &Self)` after a successful `de_thread` in exec,
/// - `free: fn(this: &Self)` when the task structure is freed (in any context, hard interrupts
///   and scheduler locks included: atomic operations only). It may also be an
///   `unsafe fn(this: &Self)`: it runs only in the task's final free, so it may take the task's
///   `owned` value with [`Owned::take_final`].
///
/// Callbacks must not sleep and must touch nothing but the extension areas: `fork` runs before
/// the child's other fields, including its process, are set up, and it also runs for the idle
/// tasks and kernel threads created before the feature's own init.
///
/// ```ignore
/// lunar::core::ext::task_ext! {
///     pub struct TaskState {
///         pub flags: AtomicU32,
///     }
///     fork: TaskState::on_fork,
/// }
/// ```
///
/// The first field may be `owned name: T`, an [`Owned`] value of `T: Send + Sync + 'static`
/// that each task can carry on the heap, when the task area of the feature's manifest says so
/// (`[ext] task = { size = .., owned = true }`; the two must match, which the build checks). The
/// key is part of the layout hash, so a module that uses the word otherwise is refused at load,
/// and a module-mode feature with it has exactly one module object, which `core/ext` refuses to
/// load when it has an exit. The structure then also gets:
///
/// - `owned(&'t Task) -> Option<&'t T>`: the task's value, if it has one;
/// - `get_or_publish(&'t Task, Flags, impl FnOnce() -> impl PinInit<T, Error>) -> Result<&'t T>`:
///   the task's value, after allocating, initializing and publishing one if there is none (a
///   candidate that loses a race with another CPU is dropped, the winner returned);
/// - `unsafe take_final(*mut task_struct) -> Option<Pin<KBox<T>>>`: for the feature's `ffi/`
///   code in the task's final free (C `free_task()`, such as an `android_vh_free_task` vendor
///   hook), which drops the returned box there. See [`Owned::take_final`] for its contract.
///
/// ```ignore
/// lunar::core::ext::task_ext! {
///     struct QiArea {
///         owned qi: Qi,
///         flags: AtomicU32,
///     }
/// }
///
/// let qi = QiArea::get_or_publish(task, GFP_ATOMIC, Qi::new)?;
///
/// // In the free hook of the feature's ffi/:
/// // SAFETY: android_vh_free_task runs in free_task() of `p`, before it is released.
/// drop(unsafe { QiArea::take_final(p) });
/// ```
///
/// The feature must take the value in every final free (a value that is not taken leaks), and
/// dropping `T` there must not sleep and must be safe from an interrupt (see
/// [`Owned::take_final`]). A loadable module publishes only once its init can no longer fail,
/// and only if it has no exit (`module!` with `permanent: true`, or C without `module_exit`): the
/// core zeroes a module's areas when it loads and unloads, which leaks published values, and
/// misses tasks that were already reaped but are still referenced, whose slots would keep a
/// value of the earlier load; `core/ext` refuses such a module that has an exit.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_task_ext {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $(#[$ometa:meta])* owned $owned:ident : $oty:ty
            $(, $(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty)* $(,)?
        }
        $(fork: $fork:path,)?
        $(exec: $exec:path,)?
        $(free: $free:path,)?
    ) => {
        $crate::__lunar_ext_struct!(@owned [$(#[$ometa])* $owned: $oty]
            $(#[$meta])* $vis struct $name { $($(#[$fmeta])* $fvis $field: $fty),* });
        $crate::__lunar_ext_self!(__lunar_ext_bind_task, $name, [$($fork)?], [$($exec)?], [$($free)?]);
        $crate::__lunar_ext_self!(__lunar_ext_check_owned, true);
        $crate::__lunar_ext_owned!($name, $owned, $oty);
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* $(,)?
        }
        $(fork: $fork:path,)?
        $(exec: $exec:path,)?
        $(free: $free:path,)?
    ) => {
        $crate::__lunar_ext_struct!($(#[$meta])* $vis struct $name { $($(#[$fmeta])* $fvis $field: $fty),* });
        $crate::__lunar_ext_self!(__lunar_ext_bind_task, $name, [$($fork)?], [$($exec)?], [$($free)?]);
        $crate::__lunar_ext_self!(__lunar_ext_check_owned, false);
    };
}

/// Fails to compile unless the manifest's `owned` key of the task area matches the structure.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_ext_check_owned {
    ($feature:ident, $owned:literal) => {
        const _: () = ::core::assert!(
            $crate::core::ext::layout::$feature::TASK_OWNED == $owned,
            "a task_ext! structure has an `owned` field exactly when [ext] task of manifest.toml has owned = true"
        );
    };
}

/// Defines this feature's per-process state, stored in the extension area of the process's
/// `signal_struct`.
///
/// All threads of a process share it, and it survives exec. The structure gets
/// `of(&Task) -> &Self`. Optional callbacks (built-in features only):
///
/// - `fork: fn(child: &Self, parent: &Self, clone_flags: u64)` when a new process is created
///   (not for new threads),
/// - `exec: fn(this: &Self)` after a successful `de_thread` in exec,
/// - `free: fn(this: &Self)` when the `signal_struct` is freed (in any context, hard interrupts
///   and scheduler locks included: atomic operations only).
///
/// Callbacks must not sleep and must touch nothing but the extension areas.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_signal_ext {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* $(,)?
        }
        $(fork: $fork:path,)?
        $(exec: $exec:path,)?
        $(free: $free:path,)?
    ) => {
        $crate::__lunar_ext_struct!($(#[$meta])* $vis struct $name { $($(#[$fmeta])* $fvis $field: $fty),* });
        $crate::__lunar_ext_self!(__lunar_ext_bind_signal, $name, [$($fork)?], [$($exec)?], [$($free)?]);
    };
}

/// Defines this feature's per-CPU state, stored in the run-queue extension area.
///
/// The structure gets `of_cpu(u32) -> Option<&'static Self>`. Other CPUs may access the same
/// area at any time; use atomics accordingly.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_rq_ext {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* $(,)?
        }
    ) => {
        $crate::__lunar_ext_struct!($(#[$meta])* $vis struct $name { $($(#[$fmeta])* $fvis $field: $fty),* });
        $crate::__lunar_ext_self!(__lunar_ext_bind_rq, $name);
    };
}

#[doc(inline)]
pub use crate::__lunar_rq_ext as rq_ext;
#[doc(inline)]
pub use crate::__lunar_signal_ext as signal_ext;
#[doc(inline)]
pub use crate::__lunar_task_ext as task_ext;

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_struct {
    (
        @owned [$(#[$ometa:meta])* $owned:ident : $oty:ty]
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* }
    ) => {
        $(#[$meta])*
        #[repr(C)]
        $vis struct $name {
            $(#[$ometa])* $owned: $crate::core::ext::Owned<$name, $oty>,
            $($(#[$fmeta])* $fvis $field: $fty),*
        }

        const _: () = {
            $crate::core::ext::assert_owned::<$oty>();
            $($crate::core::ext::assert_field::<$fty>();)*
        };

        // Not an `ExtField`: the owned value belongs to this task area alone, so the structure
        // cannot be nested in another area.
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* }
    ) => {
        $(#[$meta])*
        #[repr(C)]
        $vis struct $name {
            $($(#[$fmeta])* $fvis $field: $fty),*
        }

        const _: () = {
            $($crate::core::ext::assert_field::<$fty>();)*
        };

        // SAFETY: the structure is `repr(C)` and every field is an `ExtField` (checked above), so
        // all-zero bytes are valid, it is `Sync`, and it has no drop glue.
        unsafe impl $crate::core::ext::ExtField for $name {}
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_bind_task {
    ($feature:ident, $name:ident, [$($fork:tt)?], [$($exec:tt)?], [$($free:tt)?]) => {
        impl $name {
            const SLOT: $crate::core::ext::Slot = $crate::core::ext::checked(
                $crate::core::ext::layout::$feature::TASK,
                ::core::mem::size_of::<$name>(),
                ::core::mem::align_of::<$name>(),
            );

            /// Returns this feature's state of `task`.
            #[inline]
            pub fn of(task: &$crate::task::Task) -> &Self {
                // SAFETY: `task` is borrowed and live; its area lives as long as the task and is
                // zeroed or written only through `ExtField` types; SLOT fits `Self`.
                unsafe { Self::from_raw(task.as_ptr()) }
            }

            /// Returns this feature's state of the current task.
            #[inline]
            pub fn of_current(current: &$crate::task::Current) -> &Self {
                Self::of(current)
            }

            /// # Safety
            ///
            /// `task` must be live for the returned lifetime.
            #[inline]
            unsafe fn from_raw<'a>(task: *const $crate::bindings::task_struct) -> &'a Self {
                // SAFETY: per the caller; the area is aligned for `Self` (SLOT is checked).
                unsafe { &*$crate::core::ext::task_base(task).add(Self::SLOT.off).cast::<Self>() }
            }
        }

        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_task_fork")]
                extern "C" fn fork(
                    child: *mut $crate::bindings::task_struct,
                    parent: *mut $crate::bindings::task_struct,
                    clone_flags: u64,
                ) {
                    let callback: fn(&$name, &$name, u64) = $fork;
                    // SAFETY: the kernel calls this from copy_process with the new child and the
                    // forking task, both live for the call.
                    unsafe { callback($name::from_raw(child), $name::from_raw(parent), clone_flags) }
                }
            };
        )?
        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_task_exec")]
                extern "C" fn exec(task: *mut $crate::bindings::task_struct) {
                    let callback: fn(&$name) = $exec;
                    // SAFETY: the kernel calls this from exec with the current task.
                    unsafe { callback($name::from_raw(task)) }
                }
            };
        )?
        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_task_free")]
                extern "C" fn free(task: *mut $crate::bindings::task_struct) {
                    let callback: unsafe fn(&$name) = $free;
                    // SAFETY: the kernel calls this from free_task, the task's final free, before
                    // the memory is released, which is all that an `unsafe fn` callback may
                    // assume.
                    unsafe { callback($name::from_raw(task)) }
                }
            };
        )?

        // A second binding of the same area in one feature fails to link.
        const _: () = {
            #[export_name = concat!("__lunar_ext_claim_", stringify!($feature), "_task")]
            #[used]
            static CLAIM: u8 = 0;
        };

        $crate::__lunar_ext_modinfo!();
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_owned {
    ($name:ident, $owned:ident, $oty:ty) => {
        impl $name {
            /// Returns the value that `task` owns, if it has one.
            #[inline]
            pub fn owned(task: &$crate::task::Task) -> ::core::option::Option<&$oty> {
                Self::of(task).$owned.get()
            }

            /// Returns the value that `task` owns, after publishing one built from `init` if it
            /// has none; another CPU's winning value is returned instead of this one's.
            #[inline]
            pub fn get_or_publish<'t, I: $crate::prelude::PinInit<$oty, $crate::error::Error>>(
                task: &'t $crate::task::Task,
                flags: $crate::alloc::Flags,
                init: impl ::core::ops::FnOnce() -> I,
            ) -> $crate::error::Result<&'t $oty> {
                Self::of(task).$owned.get_or_publish(flags, init)
            }

            /// Takes the value of a task in its final free.
            ///
            /// # Safety
            ///
            /// `task` points to a task in its final free, as [`Owned::take_final`] requires.
            ///
            /// [`Owned::take_final`]: $crate::core::ext::Owned::take_final
            #[inline]
            pub unsafe fn take_final(
                task: *mut $crate::bindings::task_struct,
            ) -> ::core::option::Option<::core::pin::Pin<$crate::alloc::KBox<$oty>>> {
                // SAFETY: the caller guarantees that the task's storage is still allocated and
                // that it is in its final free, as `Owned::take_final` requires.
                unsafe { Self::from_raw(task).$owned.take_final() }
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_bind_signal {
    ($feature:ident, $name:ident, [$($fork:tt)?], [$($exec:tt)?], [$($free:tt)?]) => {
        impl $name {
            const SLOT: $crate::core::ext::Slot = $crate::core::ext::checked(
                $crate::core::ext::layout::$feature::SIGNAL,
                ::core::mem::size_of::<$name>(),
                ::core::mem::align_of::<$name>(),
            );

            /// Returns this feature's state of `task`'s process.
            #[inline]
            pub fn of(task: &$crate::task::Task) -> &Self {
                // SAFETY: the area of `task->signal` lives until the last task reference is
                // dropped, which the borrow outlives; SLOT fits `Self`.
                unsafe {
                    &*$crate::core::ext::task_signal_base(task)
                        .add(Self::SLOT.off)
                        .cast::<Self>()
                }
            }

            /// # Safety
            ///
            /// `sig` must be live for the returned lifetime.
            #[inline]
            unsafe fn from_raw<'a>(sig: *const $crate::bindings::signal_struct) -> &'a Self {
                // SAFETY: per the caller; the area is aligned for `Self` (SLOT is checked).
                unsafe { &*$crate::core::ext::signal_base(sig).add(Self::SLOT.off).cast::<Self>() }
            }
        }

        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_signal_fork")]
                extern "C" fn fork(
                    sig: *mut $crate::bindings::signal_struct,
                    parent: *mut $crate::bindings::signal_struct,
                    clone_flags: u64,
                ) {
                    let callback: fn(&$name, &$name, u64) = $fork;
                    // SAFETY: the kernel calls this from copy_signal with the new and the
                    // forking process's signal_struct, both live for the call.
                    unsafe { callback($name::from_raw(sig), $name::from_raw(parent), clone_flags) }
                }
            };
        )?
        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_signal_exec")]
                extern "C" fn exec(sig: *mut $crate::bindings::signal_struct) {
                    let callback: fn(&$name) = $exec;
                    // SAFETY: the kernel calls this from exec with the current process.
                    unsafe { callback($name::from_raw(sig)) }
                }
            };
        )?
        $(
            const _: () = {
                #[export_name = concat!("lunar_ext_", stringify!($feature), "_signal_free")]
                extern "C" fn free(sig: *mut $crate::bindings::signal_struct) {
                    let callback: fn(&$name) = $free;
                    // SAFETY: the kernel calls this before the signal_struct is released.
                    unsafe { callback($name::from_raw(sig)) }
                }
            };
        )?

        // A second binding of the same area in one feature fails to link.
        const _: () = {
            #[export_name = concat!("__lunar_ext_claim_", stringify!($feature), "_signal")]
            #[used]
            static CLAIM: u8 = 0;
        };

        $crate::__lunar_ext_modinfo!();
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_bind_rq {
    ($feature:ident, $name:ident) => {
        impl $name {
            const SLOT: $crate::core::ext::Slot = $crate::core::ext::checked(
                $crate::core::ext::layout::$feature::RQ,
                ::core::mem::size_of::<$name>(),
                ::core::mem::align_of::<$name>(),
            );

            /// Returns this feature's state of `cpu`, or `None` for a CPU that does not exist.
            #[inline]
            pub fn of_cpu(cpu: u32) -> ::core::option::Option<&'static Self> {
                let base = $crate::core::ext::rq_base(cpu);
                if base.is_null() {
                    return ::core::option::Option::None;
                }
                // SAFETY: per-CPU memory is never freed and is accessed only through `ExtField`
                // types; SLOT fits `Self`.
                ::core::option::Option::Some(unsafe { &*base.add(Self::SLOT.off).cast::<Self>() })
            }
        }

        // A second binding of the same area in one feature fails to link.
        const _: () = {
            #[export_name = concat!("__lunar_ext_claim_", stringify!($feature), "_rq")]
            #[used]
            static CLAIM: u8 = 0;
        };

        $crate::__lunar_ext_modinfo!();
    };
}

/// Records the layout hash in a module, so that loading it into a kernel with another layout
/// fails.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_ext_modinfo {
    () => {
        #[cfg(MODULE)]
        const _: () = {
            #[link_section = ".modinfo"]
            #[used(compiler)]
            static LUNAR_EXT: [u8; $crate::core::ext::layout::MODINFO.len()] =
                $crate::core::ext::layout::MODINFO;
        };
    };
}

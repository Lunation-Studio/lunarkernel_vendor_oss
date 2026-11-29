// SPDX-License-Identifier: GPL-2.0

//! Statistics files and overhead timing of the lunar core (`core/stats`).
//!
//! A feature keeps its counters in a per-CPU `static`, publishes them as
//! `/sys/kernel/lunar/<subsystem>/<feature>/stats` (one line `<name> <sum over CPUs>` each) and
//! times its hooks while `/proc/sys/lunar/core/stats/overhead` is 1:
//!
//! ```ignore
//! lunar::core::stats::counters!(static COUNTERS: 3);
//! static NAMES: [&CStr; 3] = [c_str!("events"), c_str!("event_ns"), c_str!("event_timed")];
//!
//! let dir = stats::Dir::get(c_str!("kernel"), c_str!("my_feature"))?;
//! let file = stats::File::add(&dir, &NAMES, &COUNTERS)?;
//! let _timed = stats::Timed::start(&COUNTERS, 1);
//! COUNTERS.inc(0);
//! ```
//!
//! The C equivalent is `<lunar/stats.h>`: `DEFINE_PER_CPU(u64[3], ...)`, `struct
//! lunar_stats_file`, `lunar_stats_dir_get()`, `lunar_stats_file_add()`, `lunar_stats_inc()`
//! and `lunar_stats_timed_start()`/`lunar_stats_timed_end()`.
//!
//! The functions of `core/stats` are not exported, so the generic types here only convert their
//! arguments and call the nongeneric functions of this module, which modules reach through the
//! exports of the lunar crate.

use crate::{
    bindings,
    cpu::{
        PerCpuValue,
        PossibleCpu, //
    },
    error::to_result,
    ffi::c_char,
    prelude::*, //
};
use core::{
    ptr,
    sync::atomic::{
        AtomicU64,
        Ordering, //
    }, //
};
use kernel::types::Opaque;

/// Declares a `static` of [`Counters`] in `.data..percpu`.
///
/// ```ignore
/// lunar::core::stats::counters!(static MY_COUNTERS: 4);
/// ```
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_counters {
    ($(#[$meta:meta])* $vis:vis static $name:ident: $n:expr) => {
        $(#[$meta])*
        #[link_section = ".data..percpu"]
        $vis static $name: $crate::core::stats::Counters<{ $n }> =
            // SAFETY: the initial value of a `static` in `.data..percpu`.
            unsafe { $crate::core::stats::Counters::new_percpu() };
    };
}

#[doc(inline)]
pub use crate::__lunar_counters as counters;

/// `N` per-CPU counters in a `static` declared with [`counters!`].
///
/// Increments are relaxed atomics on the current CPU's copy, safe in any context. There is no
/// safe constructor: the methods address the CPUs' copies from the address of `self`, which is
/// right only for a `static` in `.data..percpu`.
#[repr(transparent)]
pub struct Counters<const N: usize>(PerCpuValue<[AtomicU64; N]>);

impl<const N: usize> Counters<N> {
    /// The initial value of every CPU's copy: all zero. Used by [`counters!`].
    ///
    /// # Safety
    ///
    /// The value must only initialize a `static` placed in `.data..percpu` with
    /// `#[link_section]`, as [`counters!`] does.
    #[doc(hidden)]
    pub const unsafe fn new_percpu() -> Self {
        Self(PerCpuValue::new([const { AtomicU64::new(0) }; N]))
    }

    fn slot(&'static self, cpu: u32) -> Option<&'static [AtomicU64; N]> {
        let cpu = PossibleCpu::new(cpu)?;
        // SAFETY: `Counters` is only created by `new_percpu`, whose contract places the static in
        // `.data..percpu`, so the slot at a possible CPU's offset is that CPU's copy, which is
        // never freed; its elements are atomics.
        Some(unsafe { &*self.0.slot(cpu.offset()) })
    }

    /// Adds `n` to counter `idx`; an `idx` out of range is ignored.
    pub fn add(&'static self, idx: usize, n: u64) {
        // SAFETY: an FFI call with no requirements.
        let cpu = unsafe { bindings::shim_raw_cpu() };
        if let Some(counter) = self.slot(cpu).and_then(|s| s.get(idx)) {
            counter.fetch_add(n, Ordering::Relaxed);
        }
    }

    /// Adds 1 to counter `idx`.
    pub fn inc(&'static self, idx: usize) {
        self.add(idx, 1);
    }

    /// Sets counter `idx` to `n`, for a line that shows a current value instead of a count; an
    /// `idx` out of range is ignored. Any context.
    ///
    /// Only the copy of the first possible CPU is written, so the file shows `n` as long as
    /// nothing else writes `idx`: mixing [`Counters::add`] on the same `idx` shows the sum.
    /// Concurrent calls need a lock of the caller's for a defined result.
    pub fn set(&'static self, idx: usize, n: u64) {
        let first = crate::cpu::possible_cpus().next();
        if let Some(counter) = first
            .and_then(|cpu| self.slot(cpu))
            .and_then(|s| s.get(idx))
        {
            counter.store(n, Ordering::Relaxed);
        }
    }

    /// The sum of counter `idx` over all possible CPUs.
    pub fn sum(&'static self, idx: usize) -> u64 {
        crate::cpu::possible_cpus()
            .filter_map(|cpu| self.slot(cpu).and_then(|s| s.get(idx)))
            .map(|counter| counter.load(Ordering::Relaxed))
            .fold(0, u64::wrapping_add)
    }

    /// The per-CPU address of the counters, as `struct lunar_stats_file` takes it.
    fn values(&'static self) -> *mut u64 {
        ptr::from_ref(&self.0).cast_mut().cast()
    }
}

/// `LUNAR_STATS_NAME_MAX` of `core/stats`: a name is shorter.
const NAME_MAX: usize = 32;

/// `/sys/kernel/lunar/<subsys>/<feature>/`, reference counted; process context.
pub struct Dir(*mut bindings::lunar_stats_dir);

// SAFETY: the directory is reference counted by `core/stats` under its own lock.
unsafe impl Send for Dir {}

// SAFETY: `Dir` has no methods that change the directory through `&self`.
unsafe impl Sync for Dir {}

impl Dir {
    /// Takes a reference on the directory, creating it on first use.
    ///
    /// The names are `[a-z0-9_]{1,31}`; `EINVAL` otherwise, `ENOMEM` when it cannot be created.
    pub fn get(subsys: &CStr, feature: &CStr) -> Result<Dir> {
        let valid = |name: &CStr| {
            (1..NAME_MAX).contains(&name.as_bytes().len())
                && name
                    .as_bytes()
                    .iter()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
        };
        if !valid(subsys) || !valid(feature) {
            return Err(EINVAL);
        }
        let (subsys, feature) = (subsys.as_char_ptr(), feature.as_char_ptr());
        // SAFETY: both names are NUL-terminated and only read during the call.
        let dir = unsafe { bindings::lunar_stats_dir_get(subsys, feature) };
        if dir.is_null() {
            return Err(ENOMEM);
        }
        Ok(Dir(dir))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        // SAFETY: this object owns one reference on the directory.
        unsafe { bindings::lunar_stats_dir_put(self.0) };
    }
}

#[repr(C)]
struct FileData<const N: usize> {
    file: Opaque<bindings::lunar_stats_file>,
    names: [*const c_char; N],
}

/// The `stats` file of a [`Dir`]; removed on drop (process context).
///
/// It holds its own reference on the directory, so the [`Dir`] may be dropped first.
pub struct File<const N: usize>(KBox<FileData<N>>, *mut bindings::lunar_stats_dir);

// SAFETY: the file is only removed through the owner, in process context.
unsafe impl<const N: usize> Send for File<N> {}

// SAFETY: `File` has no methods that use the file through `&self`.
unsafe impl<const N: usize> Sync for File<N> {}

impl<const N: usize> File<N> {
    /// Creates the directory's `stats` file with one line per counter, in the order of `names`.
    ///
    /// Names are `[a-z0-9_]{1,31}`; `EINVAL` otherwise, `EEXIST` when the directory has one
    /// already.
    pub fn add(
        dir: &Dir,
        names: &'static [&'static CStr; N],
        counters: &'static Counters<N>,
    ) -> Result<Self> {
        let mut data = KBox::new(
            FileData {
                file: Opaque::uninit(),
                names: [ptr::null(); N],
            },
            GFP_KERNEL,
        )?;
        for (slot, name) in data.names.iter_mut().zip(names.iter()) {
            *slot = name.as_char_ptr();
        }
        let names = data.names.as_ptr();
        let nr = u32::try_from(N).map_err(|_| EINVAL)?;
        // SAFETY: the box keeps the file and the name table at fixed addresses until drop
        // removes the file; the names and counters are static.
        unsafe { file_add_raw(dir, data.file.get(), names, nr, counters.values()) }?;
        Ok(Self(data, dir.0))
    }
}

impl<const N: usize> Drop for File<N> {
    fn drop(&mut self) {
        // SAFETY: `new` added this file to this directory.
        unsafe { file_remove_raw(self.1, self.0.file.get()) };
    }
}

/// Initializes `file` and adds it to `dir`.
///
/// # Safety
///
/// `file` must be unpublished storage, and `file` and the `nr` names must stay valid until
/// [`file_remove_raw`]; `values` must be the per-CPU address of `nr` consecutive `u64`.
#[doc(hidden)]
pub unsafe fn file_add_raw(
    dir: &Dir,
    file: *mut bindings::lunar_stats_file,
    names: *const *const c_char,
    nr: u32,
    values: *mut u64,
) -> Result {
    // SAFETY: per the caller; zero is a valid state for every field, and core/stats initializes
    // the private ones. `dir` holds a reference on the directory.
    unsafe {
        ptr::write_bytes(file, 0, 1);
        (*file).names = names;
        (*file).nr = nr;
        (*file).values = values;
        to_result(bindings::lunar_stats_file_add(dir.0, file))
    }
}

/// Removes `file` from `dir`; waits for running reads.
///
/// # Safety
///
/// `file` must have been added to `dir` by [`file_add_raw`] and not removed since.
#[doc(hidden)]
pub unsafe fn file_remove_raw(
    dir: *mut bindings::lunar_stats_dir,
    file: *mut bindings::lunar_stats_file,
) {
    // SAFETY: per the caller; the file holds a reference on `dir` until this call.
    unsafe { bindings::lunar_stats_file_remove(dir, file) };
}

/// Adds the elapsed ns to counter `ns_idx` and 1 to `ns_idx + 1` on drop, only while
/// `/proc/sys/lunar/core/stats/overhead` is 1.
///
/// `ns_idx + 1` must be in range: like [`Counters::add`], an index out of range is ignored.
pub struct Timed<const N: usize> {
    counters: &'static Counters<N>,
    ns_idx: usize,
    start: u64,
}

impl<const N: usize> Timed<N> {
    /// Starts timing; any context.
    pub fn start(counters: &'static Counters<N>, ns_idx: usize) -> Self {
        Self {
            counters,
            ns_idx,
            start: timed_start_raw(),
        }
    }
}

impl<const N: usize> Drop for Timed<N> {
    fn drop(&mut self) {
        if self.start == 0 {
            return;
        }
        self.counters
            .add(self.ns_idx, timed_elapsed_raw(self.start));
        self.counters.inc(self.ns_idx.wrapping_add(1));
    }
}

/// `lunar_stats_timed_start()`: the start time, or 0 when timing is off.
#[doc(hidden)]
pub fn timed_start_raw() -> u64 {
    // SAFETY: an FFI call with no requirements; it reads the static key.
    unsafe { bindings::stats_timed_start() }
}

/// The ns since `start`, a nonzero value of [`timed_start_raw`]; 0 when the clock reads no later
/// than `start` (which may be one more than the clock it was taken from).
#[doc(hidden)]
pub fn timed_elapsed_raw(start: u64) -> u64 {
    // SAFETY: an FFI call with no requirements.
    unsafe { bindings::stats_clock() }.saturating_sub(start)
}

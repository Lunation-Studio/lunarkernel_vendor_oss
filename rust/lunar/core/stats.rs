// SPDX-License-Identifier: GPL-2.0

//! Statistics files and overhead timing of the lunar core (`core/stats`).
//!
//! A feature keeps its counters in a per-CPU `static`, publishes them as
//! `/sys/kernel/lunar/<subsystem>/<feature>/stats` (one line `<name> <sum over CPUs>` each) and
//! times its hooks while `/proc/sys/lunar/core/stats/overhead` is 1:
//!
//! ```ignore
//! lunar_core::counters! {
//!     COUNTERS {
//!         events,
//!         event_ns,
//!         event_timed,
//!     },
//! }
//!
//! let dir = stats::Dir::get(c"kernel", c"my_feature")?;
//! let file = stats::File::add(&dir, &COUNTERS)?;
//! let _timed = stats::Timed::start(&COUNTERS.event_ns, &COUNTERS.event_timed);
//! COUNTERS.events.inc();
//! ```
//!
//! The C equivalent is `<lunar/stats.h>`: `DEFINE_PER_CPU(u64[3], ...)`, `struct
//! lunar_stats_file`, `lunar_stats_dir_get()`, `lunar_stats_file_add()`, `lunar_stats_inc()`
//! and `lunar_stats_timed_start()`/`lunar_stats_timed_end()`.
//!
//! The functions of `core/stats` are not exported, so the generic types here only convert their
//! arguments and call the nongeneric functions of this module, which modules reach through the
//! exports of the lunar_core crate.

use core::{
    ptr,
    sync::atomic::{
        AtomicU64,
        Ordering, //
    }, //
};
use kernel::types::Opaque;
use lunar::{
    bindings,
    cpu::{
        PerCpuValue,
        PossibleCpu, //
    },
    error::to_result,
    ffi::c_char,
    prelude::*, //
};

/// Declares named per-CPU counters: a `static` whose fields are the counters, in the order of
/// the block, which is also the order of the lines of their `stats` file.
///
/// ```ignore
/// lunar_core::counters! {
///     /// Counters of the background path.
///     COUNTERS {
///         bg_calls,
///         bg_core,
///     },
/// }
///
/// COUNTERS.bg_calls.inc();
/// ```
///
/// A field name is the name of its line, `[a-z0-9_]{1,31}`. `pub` or `pub(crate)` before the
/// name makes the `static` and its type visible outside the module. Attributes before the name
/// (documentation, `#[cfg]`) go on the `static`, its type and the type's impl alike, so an
/// attribute that fits only a type, such as `#[repr]`, is refused.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! counters {
    ($($(#[$meta:meta])* $vis:vis $name:ident { $($field:ident),+ $(,)? }),+ $(,)?) => {
        $($crate::__lunar_counters!($(#[$meta])* $vis $name { $($field),+ });)+
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_counters {
    ($(#[$meta:meta])* $vis:vis $name:ident { $($field:ident),+ }) => {
        $crate::__lunar_counters!(
            @len { [$(::core::stringify!($field)),+].len() }
            $(#[$meta])* $vis $name { $($field),+ }
        );
    };
    (@len $n:block $(#[$meta:meta])* $vis:vis $name:ident { $($field:ident),+ }) => {
        $(#[$meta])*
        #[allow(
            non_camel_case_types,
            reason = "the type takes the name of its static, which callers usually write in capitals"
        )]
        $vis struct $name {
            $(
                #[doc = ::core::concat!("The `", ::core::stringify!($field), "` line.")]
                pub $field: $crate::stats::Counter<$n>,
            )+
            __lunar_values: &'static $crate::stats::Counters<$n>,
        }

        // The attributes go on every item, so that a `#[cfg]` removes all three.
        $(#[$meta])*
        $vis static $name: $name = {
            const N: usize = $n;
            #[link_section = ".data..percpu"]
            static VALUES: $crate::stats::Counters<N> =
                // SAFETY: the initial value of a `static` in `.data..percpu`.
                unsafe { $crate::stats::Counters::new_percpu() };
            #[allow(
                non_camel_case_types,
                reason = "the variants take the field names, which callers usually write in lower case"
            )]
            enum Index {
                $($field),+
            }
            $name {
                $($field: $crate::stats::Counter::__new(&VALUES, Index::$field as usize),)+
                __lunar_values: &VALUES,
            }
        };

        $(#[$meta])*
        impl $crate::stats::CounterSet<$n> for $name {
            const NAMES: [&'static ::core::ffi::CStr; $n] = [
                $($crate::stats::__name(::core::concat!(::core::stringify!($field), "\0"))),+
            ];

            fn counters(&'static self) -> &'static $crate::stats::Counters<$n> {
                self.__lunar_values
            }
        }
    };
}

/// A set of counters declared with [`counters!`]: the names of its lines, in order, and the
/// counters behind them.
pub trait CounterSet<const N: usize>: Sync + 'static {
    /// The line names, in the order of the block.
    const NAMES: [&'static CStr; N];

    /// The per-CPU counters, in the order of [`Self::NAMES`].
    fn counters(&'static self) -> &'static Counters<N>;
}

/// The name of a line from its NUL-terminated text, at compile time.
#[doc(hidden)]
#[inline]
pub const fn __name(text: &'static str) -> &'static CStr {
    match CStr::from_bytes_with_nul(text.as_bytes()) {
        Ok(name) => name,
        Err(_) => panic!("a counter name has a NUL byte"),
    }
}

/// One counter of a [`counters!`] set: one line of its `stats` file. Increments are relaxed
/// atomics on the current CPU's copy, safe in any context.
pub struct Counter<const N: usize> {
    set: &'static Counters<N>,
    idx: usize,
}

impl<const N: usize> Counter<N> {
    /// The counter at `idx` of `set`; used by [`counters!`].
    #[doc(hidden)]
    pub const fn __new(set: &'static Counters<N>, idx: usize) -> Self {
        Self { set, idx }
    }

    /// Adds `n`.
    pub fn add(&self, n: u64) {
        self.set.add(self.idx, n);
    }

    /// Adds 1.
    pub fn inc(&self) {
        self.set.add(self.idx, 1);
    }

    /// Sets the line to `n`, for a line that shows a current value instead of a count. Any
    /// context.
    ///
    /// Only the copy of the first possible CPU is written, so the file shows `n` as long as
    /// nothing else writes this counter: mixing [`Counter::add`] on it shows the sum.
    /// Concurrent calls need a lock of the caller's for a defined result.
    pub fn set(&self, n: u64) {
        self.set.set(self.idx, n);
    }

    /// The sum over all possible CPUs.
    pub fn sum(&self) -> u64 {
        self.set.sum(self.idx)
    }
}

/// The `N` per-CPU values behind a [`counters!`] set.
///
/// There is no safe constructor: the methods address the CPUs' copies from the address of
/// `self`, which is right only for a `static` in `.data..percpu`.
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
    fn add(&'static self, idx: usize, n: u64) {
        // SAFETY: an FFI call with no requirements.
        let cpu = unsafe { bindings::shim_raw_cpu() };
        if let Some(counter) = self.slot(cpu).and_then(|s| s.get(idx)) {
            counter.fetch_add(n, Ordering::Relaxed);
        }
    }

    /// Sets counter `idx` to `n` in the copy of the first possible CPU; an `idx` out of range is
    /// ignored.
    fn set(&'static self, idx: usize, n: u64) {
        let first = lunar::cpu::possible_cpus().next();
        if let Some(counter) = first
            .and_then(|cpu| self.slot(cpu))
            .and_then(|s| s.get(idx))
        {
            counter.store(n, Ordering::Relaxed);
        }
    }

    /// The sum of counter `idx` over all possible CPUs.
    fn sum(&'static self, idx: usize) -> u64 {
        lunar::cpu::possible_cpus()
            .filter_map(|cpu| self.slot(cpu).and_then(|s| s.get(idx)))
            .map(|counter| counter.load(Ordering::Relaxed))
            .fold(0, u64::wrapping_add)
    }

    /// The per-CPU address of the counters, as `struct lunar_stats_file` takes it.
    fn values(&'static self) -> *mut u64 {
        ptr::from_ref(&self.0).cast_mut().cast()
    }
}

/// `STATS_NAME_MAX` of `core/stats`: a name is shorter.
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
            (1..NAME_MAX).contains(&name.to_bytes().len())
                && name
                    .to_bytes()
                    .iter()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
        };
        if !valid(subsys) || !valid(feature) {
            return Err(EINVAL);
        }
        let (subsys, feature) = (subsys.as_ptr().cast(), feature.as_ptr().cast());
        // SAFETY: both names are NUL-terminated and only read during the call.
        let dir = unsafe { bindings::lunar_stats_dir_get(subsys, feature) };
        if dir.is_null() {
            return Err(ENOMEM);
        }
        Ok(Dir(dir))
    }

    /// The directory's kobject, for a feature that adds files or subdirectories of its own
    /// next to the `stats` file; process context.
    pub fn kobj(&self) -> Result<lunar::sysfs::KObj> {
        // SAFETY: this object holds a reference on the directory, which keeps its kobject.
        let raw = unsafe { bindings::lunar_stats_dir_kobj(self.0) };
        // SAFETY: the kobject is live while the directory is; the result takes its own reference.
        unsafe { lunar::sysfs::KObj::from_raw_get(raw) }.ok_or(ENOENT)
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
    /// Creates the directory's `stats` file with one line per counter of `set`, in the order of
    /// its block.
    ///
    /// Names are `[a-z0-9_]{1,31}`; `EINVAL` otherwise, `EEXIST` when the directory has one
    /// already.
    pub fn add<S: CounterSet<N>>(dir: &Dir, set: &'static S) -> Result<Self> {
        let names = &S::NAMES;
        let counters = set.counters();
        let mut data = KBox::new(
            FileData {
                file: Opaque::uninit(),
                names: [ptr::null(); N],
            },
            GFP_KERNEL,
        )?;
        for (slot, name) in data.names.iter_mut().zip(names.iter()) {
            *slot = name.as_ptr().cast();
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

/// Adds the elapsed ns to one counter and 1 to another on drop, only while
/// `/proc/sys/lunar/core/stats/overhead` is 1.
pub struct Timed<const N: usize, const M: usize> {
    ns: &'static Counter<N>,
    count: &'static Counter<M>,
    start: u64,
}

impl<const N: usize, const M: usize> Timed<N, M> {
    /// Starts timing; any context. The drop adds the elapsed ns to `ns` and 1 to `count`.
    pub fn start(ns: &'static Counter<N>, count: &'static Counter<M>) -> Self {
        Self {
            ns,
            count,
            start: timed_start_raw(),
        }
    }
}

impl<const N: usize, const M: usize> Drop for Timed<N, M> {
    fn drop(&mut self) {
        if self.start == 0 {
            return;
        }
        self.ns.add(timed_elapsed_raw(self.start));
        self.count.inc();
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

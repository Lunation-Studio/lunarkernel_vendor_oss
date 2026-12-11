// SPDX-License-Identifier: GPL-2.0

//! Files in the cgroup v1 directories of a controller, declared with
//! [`cgroup!`](crate::cgroup!).
//!
//! ```ignore
//! lunar::cgroup! {
//!     MCTRL_FILES {
//!         controller: memory,
//!         prefix: mctrl,
//!         score {
//!             read_u64: score_read,
//!             write_u64: score_write,
//!         },
//!         group_param {
//!             root_only: true,
//!             show: group_param_show,
//!             write: group_param_write,
//!         },
//!     },
//! }
//!
//! lunar::cgroup! {
//!     PREFER_FILES {
//!         controller: cpu,
//!         prefer_order {
//!             read_s64: prefer_order_read,
//!             write_s64: prefer_order_write,
//!         },
//!     },
//! }
//!
//! fn score_read(memcg: &MemCgroup) -> Result<u64> { .. }
//! fn score_write(memcg: &MemCgroup, value: u64) -> Result { .. }
//! fn group_param_show(memcg: &MemCgroup, m: &SeqFile) -> Result { .. }
//! fn group_param_write(memcg: &MemCgroup, input: &CStr) -> Result { .. }
//! fn prefer_order_read(css: &Css) -> Result<i64> { .. }
//! fn prefer_order_write(css: &Css, value: i64) -> Result { .. }
//!
//! let files = MCTRL_FILES.register()?;   // memory.mctrl.score, memory.mctrl.group_param
//! let prefer = PREFER_FILES.register()?; // cpu.prefer_order
//! ```
//!
//! The same in C:
//!
//! ```c
//! static struct cftype mctrl_files[] = {
//!     { .name = "mctrl.score", .read_u64 = score_read, .write_u64 = score_write },
//!     { .name = "mctrl.group_param", .flags = CFTYPE_ONLY_ON_ROOT,
//!       .seq_show = group_param_show, .write = group_param_write },
//!     { }
//! };
//! static struct cftype prefer_files[] = {
//!     { .name = "prefer_order", .read_s64 = prefer_order_read,
//!       .write_s64 = prefer_order_write },
//!     { }
//! };
//! cgroup_add_legacy_cftypes(&memory_cgrp_subsys, mctrl_files);
//! cgroup_add_legacy_cftypes(&cpu_cgrp_subsys, prefer_files);
//! cgroup_rm_cftypes(prefer_files);
//! cgroup_rm_cftypes(mctrl_files);
//! ```
//!
//! A handler's first argument is the group the file belongs to: [`MemCgroup`] for the memory
//! controller, the controller's [`Css`] for the cpu controller. A read handler's error comes out
//! as C returns `-errno` from `read_u64`: the file reads the errno as a number (`-EPERM` reads
//! 18446744073709551615 from a `u64` file, -1 from an `i64` one). A `write` handler's success
//! writes the whole input. Handlers run in process context and may sleep.

use crate::bindings;
use crate::cgroup::{
    Css,
    MemCgroup, //
};
use crate::error::{
    code::EBUSY,
    to_result,
    Error,
    Result, //
};
use crate::ffi::{
    c_char,
    c_int,
    c_void, //
};
use core::ffi::CStr;
use core::marker::PhantomData;
use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};
use kernel::types::Opaque;

pub use kernel::seq_file::SeqFile;
pub use kernel::seq_print;

/// A controller that [`cgroup!`](crate::cgroup!) adds files to: [`Memory`] or [`Cpu`].
pub trait Controller: sealed::Sealed {}

/// The group that a file handler of controller `C` gets.
pub type Group<C> = <C as sealed::Sealed>::Group;

mod sealed {
    use super::*;

    /// What the registration and the trampolines need of a controller. Only this module can name
    /// it, so feature code cannot turn the css of another controller into a group.
    pub trait Sealed {
        /// The group that the handlers get.
        type Group;

        /// The controller's `enum cgroup_subsys_id`.
        const ID: c_int;

        /// The group of `css`, which belongs to a file of this controller.
        fn group(css: &Css) -> &Self::Group;
    }
}

/// The memory controller (`controller: memory`); handlers get the [`MemCgroup`].
pub enum Memory {}

impl sealed::Sealed for Memory {
    type Group = MemCgroup;

    const ID: c_int = bindings::cgroup_subsys_id_memory_cgrp_id as c_int;

    fn group(css: &Css) -> &MemCgroup {
        // SAFETY: only the trampolines call this, with the css of a file that Table::register
        // added to the memory controller: the css of a memcg, which lives as long as its css.
        unsafe { MemCgroup::from_raw(bindings::memcg_of_css(css.as_ptr())) }
    }
}

impl Controller for Memory {}

/// The cpu controller (`controller: cpu`); handlers get its [`Css`].
pub enum Cpu {}

impl sealed::Sealed for Cpu {
    type Group = Css;

    const ID: c_int = bindings::cgroup_subsys_id_cpu_cgrp_id as c_int;

    fn group(css: &Css) -> &Css {
        css
    }
}

impl Controller for Cpu {}

/// The handlers of one file; [`cgroup!`](crate::cgroup!) implements the ones a file names and
/// sets only those in its C entry.
#[doc(hidden)]
pub trait Handlers<C: Controller> {
    /// `read_u64`.
    fn read_u64(_group: &Group<C>) -> Result<u64> {
        Err(crate::error::code::EINVAL)
    }

    /// `write_u64`.
    fn write_u64(_group: &Group<C>, _value: u64) -> Result {
        Err(crate::error::code::EINVAL)
    }

    /// `read_s64`.
    fn read_s64(_group: &Group<C>) -> Result<i64> {
        Err(crate::error::code::EINVAL)
    }

    /// `write_s64`.
    fn write_s64(_group: &Group<C>, _value: i64) -> Result {
        Err(crate::error::code::EINVAL)
    }

    /// `seq_show`.
    fn show(_group: &Group<C>, _m: &SeqFile) -> Result {
        Err(crate::error::code::EINVAL)
    }

    /// `write`.
    fn write(_group: &Group<C>, _input: &CStr) -> Result {
        Err(crate::error::code::EINVAL)
    }
}

/// A file entry with its name and flags and no handlers; the declaration sets the handlers.
#[doc(hidden)]
pub const fn file(name: &str, root_only: bool, not_on_root: bool) -> bindings::cftype {
    // SAFETY: a zeroed cftype is C's `{ }`: no handlers, no flags, empty name.
    let mut file: bindings::cftype = unsafe { core::mem::zeroed() };
    let bytes = name.as_bytes();
    assert!(
        bytes.len() < bindings::MAX_CFTYPE_NAME as usize,
        "a cgroup file name has at most 63 bytes"
    );
    let mut i = 0;
    while i < bytes.len() {
        file.name[i] = bytes[i] as c_char;
        i += 1;
    }
    if root_only {
        file.flags |= bindings::CFTYPE_ONLY_ON_ROOT;
    }
    if not_on_root {
        file.flags |= bindings::CFTYPE_NOT_ON_ROOT;
    }
    file
}

/// The terminating `{ }` entry.
#[doc(hidden)]
pub const fn end() -> bindings::cftype {
    file("", false, false)
}

/// The `N - 1` files of one declaration of controller `C` and their terminating entry, which the
/// cgroup core writes into while they are added.
#[doc(hidden)]
pub struct Table<C: Controller, const N: usize> {
    files: Opaque<[bindings::cftype; N]>,
    added: AtomicBool,
    _controller: PhantomData<C>,
}

// SAFETY: the cgroup core writes the entries only under cgroup_mutex, between add and remove,
// and `added` lets one registration own them at a time.
unsafe impl<C: Controller, const N: usize> Sync for Table<C, N> {}

impl<C: Controller, const N: usize> Table<C, N> {
    /// The files, ending with [`end`].
    ///
    /// # Safety
    ///
    /// Every entry but the last comes from [`file`] with a non-empty name and at most its
    /// handler fields set to the trampolines of this module for controller `C`; the last is
    /// [`end`]. The cgroup core stops at the first empty name and trusts the other fields
    /// (`file_offset`, `private`, `kf_ops`).
    pub const unsafe fn new(files: [bindings::cftype; N]) -> Self {
        Self {
            files: Opaque::new(files),
            added: AtomicBool::new(false),
            _controller: PhantomData,
        }
    }

    /// Adds the files to every cgroup directory of the controller (C
    /// `cgroup_add_legacy_cftypes()`). Process context. `EBUSY` while an earlier registration of
    /// the same files lives.
    pub fn register(&'static self) -> Result<Registration> {
        if self.added.swap(true, Ordering::Acquire) {
            return Err(EBUSY);
        }
        let files = self.files.get().cast::<bindings::cftype>();
        // SAFETY: `added` gives this call the entries, which end with a zeroed entry and stay at
        // their static address while added; their handlers are the trampolines of C::ID.
        if let Err(err) = to_result(unsafe { bindings::cgroup_files_add(C::ID, files) }) {
            self.added.store(false, Ordering::Release);
            return Err(err);
        }
        Ok(Registration {
            files,
            added: &self.added,
        })
    }
}

/// Added cgroup files. Dropping it removes them (C `cgroup_rm_cftypes()`), in process context.
///
/// `Drop` is the only thing that removes the files. Do not `mem::forget` or otherwise leak one
/// in a module that can be unloaded or whose init can still fail: the files then stay while the
/// kernel frees the module.
pub struct Registration {
    files: *mut bindings::cftype,
    added: &'static AtomicBool,
}

// SAFETY: removal takes cgroup_mutex and may run on any task.
unsafe impl Send for Registration {}

// SAFETY: the registration exposes no operation through a shared reference.
unsafe impl Sync for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: these entries were added by Table::register and this value owns them.
        unsafe { bindings::cgroup_files_rm(self.files) };
        self.added.store(false, Ordering::Release);
    }
}

/// Writes `bytes` to a `show` handler's output as they are (C `seq_write()`), for text that
/// is not UTF-8 or holds bytes that `seq_print!` would format.
///
/// ```ignore
/// // C: seq_printf(m, "%s\n", ctrl->name);
/// seq_write(m, name);
/// seq_write(m, b"\n");
/// ```
///
/// When the output buffer is full, the seq file core retries the handler with a bigger one, as
/// it does for `seq_printf()`.
pub fn seq_write(m: &SeqFile, bytes: &[u8]) {
    let m = core::ptr::from_ref(m)
        .cast_mut()
        .cast::<bindings::seq_file>();
    // SAFETY: `SeqFile` is a transparent wrapper of the C seq file, which the borrow keeps live
    // for the handler call; C copies at most `bytes.len()` bytes from the borrowed slice.
    unsafe { bindings::seq_write(m, bytes.as_ptr().cast(), bytes.len()) };
}

fn read_value<T>(result: Result<T>, errno: impl FnOnce(c_int) -> T) -> T {
    result.unwrap_or_else(|err: Error| errno(err.to_errno()))
}

/// Keeps the trampolines of one kind from being folded into those of another. LLVM's
/// MergeFunctions folds functions with the same IR without comparing their kCFI types, and a
/// `u64` and an `s64` trampoline differ only in the C type: folded, the cgroup core's call
/// through one field lands on the other type's kCFI check and panics. A marker per kind keeps
/// their IR apart; trampolines of the same kind may still fold, also across controllers, as
/// they share the C type.
#[inline(always)]
fn kind_marker(kind: u8) {
    core::hint::black_box(kind);
}

/// C `read_u64` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by the cgroup core with a live css of controller `C`.
#[doc(hidden)]
pub unsafe extern "C" fn read_u64<C: Controller, T: Handlers<C>>(
    css: *mut bindings::cgroup_subsys_state,
    _file: *mut bindings::cftype,
) -> u64 {
    kind_marker(1);
    // SAFETY: the open file keeps its css live for the call; Css is a transparent wrapper.
    let css = unsafe { &*css.cast::<Css>() };
    // As C `return -EPERM;` from a function returning u64.
    read_value(T::read_u64(C::group(css)), |errno| errno as u64)
}

/// C `write_u64` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by the cgroup core with a live css of controller `C`.
#[doc(hidden)]
pub unsafe extern "C" fn write_u64<C: Controller, T: Handlers<C>>(
    css: *mut bindings::cgroup_subsys_state,
    _file: *mut bindings::cftype,
    value: u64,
) -> c_int {
    kind_marker(2);
    // SAFETY: the open file keeps its css live for the call; Css is a transparent wrapper.
    let css = unsafe { &*css.cast::<Css>() };
    match T::write_u64(C::group(css), value) {
        Ok(()) => 0,
        Err(err) => err.to_errno(),
    }
}

/// C `read_s64` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by the cgroup core with a live css of controller `C`.
#[doc(hidden)]
pub unsafe extern "C" fn read_s64<C: Controller, T: Handlers<C>>(
    css: *mut bindings::cgroup_subsys_state,
    _file: *mut bindings::cftype,
) -> i64 {
    kind_marker(3);
    // SAFETY: the open file keeps its css live for the call; Css is a transparent wrapper.
    let css = unsafe { &*css.cast::<Css>() };
    read_value(T::read_s64(C::group(css)), i64::from)
}

/// C `write_s64` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by the cgroup core with a live css of controller `C`.
#[doc(hidden)]
pub unsafe extern "C" fn write_s64<C: Controller, T: Handlers<C>>(
    css: *mut bindings::cgroup_subsys_state,
    _file: *mut bindings::cftype,
    value: i64,
) -> c_int {
    kind_marker(4);
    // SAFETY: the open file keeps its css live for the call; Css is a transparent wrapper.
    let css = unsafe { &*css.cast::<Css>() };
    match T::write_s64(C::group(css), value) {
        Ok(()) => 0,
        Err(err) => err.to_errno(),
    }
}

/// C `seq_show` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by the cgroup core with the seq file of an open file of controller `C`.
#[doc(hidden)]
pub unsafe extern "C" fn show<C: Controller, T: Handlers<C>>(
    m: *mut bindings::seq_file,
    _v: *mut c_void,
) -> c_int {
    kind_marker(5);
    // SAFETY: the open file keeps its seq file, whose private data is the kernfs open file (C
    // `seq_css()`), and its css live for the call; Css is a transparent wrapper, and the seq file
    // is used only through SeqFile.
    let (css, file) = unsafe {
        let css = bindings::of_css((*m).private.cast());
        (&*css.cast::<Css>(), SeqFile::from_raw(m))
    };
    match T::show(C::group(css), file) {
        Ok(()) => 0,
        Err(err) => err.to_errno(),
    }
}

/// C `write` of a file of controller `C` with handlers `T`.
///
/// # Safety
///
/// Called by kernfs with an open file of controller `C` and its NUL-terminated copy of the
/// input.
#[doc(hidden)]
pub unsafe extern "C" fn write<C: Controller, T: Handlers<C>>(
    of: *mut bindings::kernfs_open_file,
    buf: *mut c_char,
    nbytes: usize,
    _off: bindings::loff_t,
) -> isize {
    kind_marker(6);
    // SAFETY: the open file keeps its css live for the call; Css is a transparent wrapper, and
    // kernfs terminates its copy of the input at nbytes.
    let (css, input) = unsafe {
        (
            &*bindings::of_css(of).cast::<Css>(),
            CStr::from_ptr(buf.cast()),
        )
    };
    match T::write(C::group(css), input) {
        Ok(()) => nbytes as isize,
        Err(err) => err.to_errno() as isize,
    }
}

/// The expansion of [`cgroup!`](crate::cgroup!).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __cgroup {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         controller: $controller:ident, entries: [$(
        { attrs: [$($file_attrs:tt)*], ty: $ty:ident, name: $file:literal,
          root_only: ($root_only:expr), not_on_root: ($not_on_root:expr),
          read_u64: $read_u64:tt, write_u64: $write_u64:tt, read_s64: $read_s64:tt,
          write_s64: $write_s64:tt, show: $show:tt, write: $write:tt, },
    )*], },)*) => {
        $($($attrs)*
        /// Declared cgroup files and their registration method.
        #[allow(non_camel_case_types, reason = "declaration names are often uppercase")]
        $vis struct $name;
        $($attrs)*
        impl $name {
            /// Adds the files to every cgroup directory of the controller; dropping the result
            /// removes them.
            $vis fn register(&self) -> $crate::error::Result<$crate::cgroup::files::Registration> {
                type Controller = $crate::cgroup::files::$controller;
                $(
                    $($file_attrs)*
                    #[allow(non_camel_case_types, reason = "named after the file")]
                    struct $ty;
                    $($file_attrs)*
                    impl $crate::cgroup::files::Handlers<Controller> for $ty {
                        $crate::__cgroup!(@handler read_u64 $read_u64);
                        $crate::__cgroup!(@handler write_u64 $write_u64);
                        $crate::__cgroup!(@handler read_s64 $read_s64);
                        $crate::__cgroup!(@handler write_s64 $write_s64);
                        $crate::__cgroup!(@handler show $show);
                        $crate::__cgroup!(@handler write $write);
                    }
                )*
                const LEN: usize = <[()]>::len(&[$($($file_attrs)* (),)*]) + 1;
                const FILES: [$crate::bindings::cftype; LEN] = [
                    $($($file_attrs)* {
                        #[allow(unused_mut, reason = "every file sets at least one handler")]
                        let mut file = $crate::cgroup::files::file($file, $root_only, $not_on_root);
                        $crate::__cgroup!(@set file $ty read_u64 $read_u64);
                        $crate::__cgroup!(@set file $ty write_u64 $write_u64);
                        $crate::__cgroup!(@set file $ty read_s64 $read_s64);
                        $crate::__cgroup!(@set file $ty write_s64 $write_s64);
                        $crate::__cgroup!(@set file $ty seq_show $show);
                        $crate::__cgroup!(@set file $ty write $write);
                        file
                    },)*
                    $crate::cgroup::files::end(),
                ];
                static TABLE: $crate::cgroup::files::Table<Controller, LEN> =
                    // SAFETY: each entry of FILES but the last is a file() with the non-empty
                    // name that lunar::cgroup! checked and the trampolines of its own handlers
                    // for this controller; the last is end().
                    unsafe { $crate::cgroup::files::Table::new(FILES) };
                TABLE.register()
            }
        })*
    };
    (@handler $op:ident []) => {};
    (@handler read_u64 [$handler:path]) => {
        fn read_u64(
            group: &$crate::cgroup::files::Group<Controller>,
        ) -> $crate::error::Result<u64> {
            $handler(group)
        }
    };
    (@handler write_u64 [$handler:path]) => {
        fn write_u64(
            group: &$crate::cgroup::files::Group<Controller>,
            value: u64,
        ) -> $crate::error::Result {
            $handler(group, value)
        }
    };
    (@handler read_s64 [$handler:path]) => {
        fn read_s64(
            group: &$crate::cgroup::files::Group<Controller>,
        ) -> $crate::error::Result<i64> {
            $handler(group)
        }
    };
    (@handler write_s64 [$handler:path]) => {
        fn write_s64(
            group: &$crate::cgroup::files::Group<Controller>,
            value: i64,
        ) -> $crate::error::Result {
            $handler(group, value)
        }
    };
    (@handler show [$handler:path]) => {
        fn show(
            group: &$crate::cgroup::files::Group<Controller>,
            m: &$crate::cgroup::files::SeqFile,
        ) -> $crate::error::Result {
            $handler(group, m)
        }
    };
    (@handler write [$handler:path]) => {
        fn write(
            group: &$crate::cgroup::files::Group<Controller>,
            input: &::core::ffi::CStr,
        ) -> $crate::error::Result {
            $handler(group, input)
        }
    };
    (@set $file:ident $ty:ident $field:ident []) => {};
    (@set $file:ident $ty:ident seq_show [$handler:path]) => {
        $file.seq_show = Some($crate::cgroup::files::show::<Controller, $ty>);
    };
    (@set $file:ident $ty:ident $field:ident [$handler:path]) => {
        $file.$field = Some($crate::cgroup::files::$field::<Controller, $ty>);
    };
}

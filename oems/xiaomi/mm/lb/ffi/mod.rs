// SPDX-License-Identifier: GPL-2.0-only

//! Raw Linux callbacks and references for the launch collector.

#![allow(unsafe_code)]

use core::fmt;
use lunar::error::to_result;
use lunar::ffi::c_void;
use lunar::prelude::*;
use lunar::uaccess::UserPtr;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Observation {
    pub ino: u64,
    pub dev: u64,
    pub sec: i64,
    pub nsec: i64,
    pub pages: u64,
    pub first: u64,
    pub end: u64,
    pub path: [u8; 256],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Mapping {
    pub addr: u64,
    pub end: u64,
    pub ino: u64,
    pub dev: u64,
    pub pgoff: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Options {
    pub swapin_us: u64,
    pub lock_us: u64,
    pub segments: u32,
    pub apps: u32,
    pub fadvise: bool,
    pub mark_anon: bool,
    pub stop_swapin: bool,
    pub stop_lock: bool,
    pub only_collect: bool,
    pub pinfile: bool,
    pub filetype: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Identity {
    pub mm: usize,
    pub start: u64,
    pub exec: u64,
}

#[repr(C)]
struct RawTarget {
    mm: *mut c_void,
    start: u64,
    exec: u64,
}

lunar::sync::global_lock! {
    // SAFETY: Initialized before publishing proc, ioctl, or trace callbacks.
    pub(super) unsafe(uninit) static COLLECTING: SpinLock<super::Collection> = super::Collection { active: None, owner: Some(0) };
}

lunar::sync::global_lock! {
    // SAFETY: Initialized before publishing proc, ioctl, or trace callbacks.
    pub(super) unsafe(uninit) static COLD: Mutex<KVec<super::Profile>> = KVec::new();
}

lunar::sync::global_lock! {
    // SAFETY: Initialized before publishing proc, ioctl, or trace callbacks.
    pub(super) unsafe(uninit) static HOT: SpinLock<super::hot::Hot> = super::hot::Hot::EMPTY;
}

pub(crate) struct Target(RawTarget);

pub(crate) struct Seq(*mut c_void);

extern "C" {
    fn lunar_lb_start() -> i32;
    fn lunar_lb_stop();
    fn lunar_lb_options(out: *mut Options);
    fn lunar_lb_target_get(pid: u32, uid: u32, target: *mut RawTarget) -> i32;
    fn lunar_lb_target_put(mm: *mut c_void);
    fn lunar_lb_walk(mm: *mut c_void, snapshot: *mut c_void, mark_anon: bool) -> i32;
    fn lunar_lb_advise(
        mm: *mut c_void,
        map: *const Mapping,
        limit_us: u64,
        elapsed: *mut u64,
    ) -> i32;
    fn ktime_get() -> i64;
    fn seq_write(seq: *mut c_void, bytes: *const u8, size: usize) -> i32;
}

pub(crate) fn start() -> Result {
    // SAFETY: Global locks are initialized once before callbacks are published.
    unsafe {
        COLD.init();
        COLLECTING.init();
        HOT.init();
    }
    super::hot::prepare()?;
    // SAFETY: Module registration runs once in process context.
    let result = to_result(unsafe { lunar_lb_start() });
    if result.is_err() {
        super::hot::clear();
    }
    result
}

pub(crate) fn stop() {
    // SAFETY: Module exit owns the registrations and drains all callbacks.
    unsafe { lunar_lb_stop() };
}

pub(crate) fn options() -> Options {
    let mut value = Options::default();
    // SAFETY: The helper writes exactly one valid options structure.
    unsafe { lunar_lb_options(&mut value) };
    value
}

pub(crate) fn now() -> u64 {
    // SAFETY: ktime_get accepts calls from process and atomic contexts.
    unsafe { ktime_get() as u64 }
}

impl Target {
    pub(crate) fn get(pid: u32, uid: u32) -> Result<Self> {
        let mut value = RawTarget {
            mm: core::ptr::null_mut(),
            start: 0,
            exec: 0,
        };
        // SAFETY: The output is writable and the ioctl runs in process context.
        to_result(unsafe { lunar_lb_target_get(pid, uid, &mut value) })?;
        Ok(Self(value))
    }

    pub(crate) fn identity(&self) -> Identity {
        Identity {
            mm: self.0.mm as usize,
            start: self.0.start,
            exec: self.0.exec,
        }
    }

    pub(crate) fn walk(&self, snapshot: &mut super::hot::Snapshot, mark_anon: bool) -> Result {
        // SAFETY: The target pins mm_users and the synchronous callback exclusively borrows snapshot.
        to_result(unsafe {
            lunar_lb_walk(self.0.mm, core::ptr::from_mut(snapshot).cast(), mark_anon)
        })
    }

    pub(crate) fn advise(&self, map: &Mapping, limit_us: u64, elapsed: &mut u64) -> i32 {
        // SAFETY: The mm and both referenced buffers remain live for the synchronous call.
        unsafe { lunar_lb_advise(self.0.mm, map, limit_us, elapsed) }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: Each successful get retains one mm_users reference.
        unsafe { lunar_lb_target_put(self.0.mm) };
    }
}

impl fmt::Write for Seq {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        // SAFETY: The seq file and the string remain live during the proc callback.
        if unsafe { seq_write(self.0, text.as_ptr(), text.len()) } == 0 {
            Ok(())
        } else {
            Err(fmt::Error)
        }
    }
}

#[no_mangle]
extern "C" fn lunar_lb_add_mapping(snapshot: *mut c_void, map: *const Mapping, anon: bool) -> i32 {
    // SAFETY: Both objects are borrowed for this synchronous page walk callback.
    unsafe { (&mut *snapshot.cast::<super::hot::Snapshot>()).add(*map, anon) }
}

#[no_mangle]
extern "C" fn lunar_lb_collecting(pid: u32, uid: u32) -> bool {
    super::collecting(pid, uid)
}

#[no_mangle]
extern "C" fn lunar_lb_observe(pid: u32, uid: u32, obs: *const Observation) {
    // SAFETY: The trace callback passes a complete initialized stack record.
    super::observe(pid, uid, unsafe { *obs });
}

#[no_mangle]
extern "C" fn lunar_lb_mm_dead(mm: *mut c_void) {
    super::hot::mm_dead(mm as usize);
}

#[no_mangle]
extern "C" fn lunar_lb_ioctl(command: u32, arg: *mut c_void) -> isize {
    super::ioctl(command, UserPtr::from_ptr(arg)).map_or_else(|err| err.to_errno() as isize, |()| 0)
}

#[no_mangle]
extern "C" fn lunar_lb_show(seq: *mut c_void, hot: bool) -> i32 {
    let mut out = Seq(seq);
    let result = if hot {
        super::hot::show(&mut out)
    } else {
        super::show(&mut out)
    };
    result.map_or_else(|err| err.to_errno(), |()| 0)
}

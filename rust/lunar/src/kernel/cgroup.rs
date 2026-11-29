// SPDX-License-Identifier: GPL-2.0

//! Cgroup references and a rename-safe current-cpuset name query.

use crate::bindings;
use core::ptr::NonNull;
use kernel::str::CStr;
use kernel::types::Opaque;

/// An owned memcg css reference. Dropping it releases exactly that reference.
pub struct MemCgroupRef(NonNull<bindings::mem_cgroup>);

// SAFETY: css references may be transferred between tasks; no unsynchronised fields are exposed.
unsafe impl Send for MemCgroupRef {}

// SAFETY: only a pointer accessor and reference-count operations are exposed.
unsafe impl Sync for MemCgroupRef {}

impl MemCgroupRef {
    /// Borrows the cgroup protected by this owned css reference.
    pub fn as_memcg(&self) -> &MemCgroup {
        // SAFETY: this instance holds the css reference for the returned borrow.
        unsafe { MemCgroup::from_raw(self.as_ptr()) }
    }

    /// Takes an additional reference, or returns `None` for NULL (memcg disabled).
    ///
    /// # Safety
    ///
    /// For non-NULL pointers the caller must already hold a live memcg/css reference for this
    /// call. RCU alone is insufficient: `css_get`, rather than `css_tryget`, is used.
    pub unsafe fn from_raw(ptr: *mut bindings::mem_cgroup) -> Option<Self> {
        let ptr = NonNull::new(ptr)?;
        // SAFETY: the caller already holds a reference; css_get adds the one we own.
        unsafe { bindings::shim_memcg_get(ptr.as_ptr()) };
        Some(Self(ptr))
    }

    /// A borrowed pointer, valid while this reference exists; does not transfer ownership.
    pub fn as_ptr(&self) -> *mut bindings::mem_cgroup {
        self.0.as_ptr()
    }
}

impl Clone for MemCgroupRef {
    fn clone(&self) -> Self {
        // SAFETY: self already owns a live css reference.
        unsafe { bindings::shim_memcg_get(self.as_ptr()) };
        Self(self.0)
    }
}

impl Drop for MemCgroupRef {
    fn drop(&mut self) {
        // SAFETY: this instance owns the reference being put and does not use it afterwards.
        unsafe { bindings::shim_memcg_put(self.as_ptr()) };
    }
}

/// Supported subsystem identifiers.
pub enum SubsysId {
    /// The cpuset subsystem.
    Cpuset,
}

/// Compares the last component of current's subsystem path, with RCU and rename protection.
///
/// Call in current process context. Paths of 127 bytes or longer count as unequal, exactly as
/// dynamic_readahead's C shim. No lock need be held by the caller.
pub fn current_css_name_eq(subsys: SubsysId, name: &CStr) -> bool {
    let SubsysId::Cpuset = subsys;
    cpuset_query(name, None) == 1
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
/// A memcg borrowed while its caller holds a live css reference.
///
/// This type exposes no fields or RCU-only constructor. Hook adapters establish
/// the reference guarantee from shrink_slab's reclaim caller, for one callback.
#[repr(transparent)]
pub struct MemCgroup(Opaque<bindings::mem_cgroup>);

impl MemCgroup {
    /// Borrows a non-NULL memcg while a css reference is held.
    ///
    /// # Safety
    ///
    /// `ptr` is aligned, non-NULL and live under a css reference for `'a`.
    /// RCU protection alone does not satisfy this requirement.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::mem_cgroup) -> &'a Self {
        // SAFETY: caller guarantees the counted object and lifetime; Opaque is transparent.
        unsafe { &*ptr.cast() }
    }

    /// Takes a css reference that may outlive the hook and move to a reclaim thread.
    pub fn to_owned(&self) -> MemCgroupRef {
        // SAFETY: the borrowed type's invariant includes an existing live css reference.
        unsafe { MemCgroupRef::from_raw(self.0.get()) }.expect("non-NULL borrowed memcg")
    }

    pub(crate) fn as_ptr(&self) -> *mut bindings::mem_cgroup {
        self.0.get()
    }
}

/// A copied top-level scheduler cgroup identity, independent of its RCU lifetime.
pub struct SchedGroupSnapshot {
    path: [u8; 257],
    level: i32,
    id: u32,
}

impl SchedGroupSnapshot {
    /// Child name, without its leading slash.
    pub fn name(&self) -> &crate::prelude::CStr {
        let bytes = &self.path[1..];
        let end = bytes
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(bytes.len() - 1);
        // SAFETY: C copied a terminated path into the zero-initialized buffer; first NUL selected.
        unsafe { kernel::str::CStr::from_bytes_with_nul_unchecked(&bytes[..=end]) }
    }

    /// Original cgroup level (one for successful snapshots).
    pub fn level(&self) -> i32 {
        self.level
    }

    /// Scheduler controller css id.
    pub fn id(&self) -> u32 {
        self.id
    }
}

/// Copies a root child's scheduler identity under RCU and kernfs path protection.
pub fn sched_group_snapshot(
    css: &crate::export::Object<crate::bindings::cgroup_subsys_state>,
) -> Option<SchedGroupSnapshot> {
    let mut result = SchedGroupSnapshot {
        path: [0; 257],
        level: 0,
        id: 0,
    };
    // SAFETY: the C export caller retains css and its cgroup; output buffers are exclusively
    // borrowed and bounded. The C helper obtains RCU and kernfs's rename protection.
    let ret = unsafe {
        crate::bindings::sched_group_snapshot(
            css.as_ptr(),
            result.path.as_mut_ptr().cast(),
            257,
            &mut result.level,
            &mut result.id,
        )
    };
    if ret < 0 {
        None
    } else {
        Some(result)
    }
}

/// Matches the last component of current's cpuset path from a lockless cache of top-level names.
///
/// With `prefix`, the component only has to start with `name`. The root cpuset's component is
/// empty. Returns `None` when the cache cannot answer: the cgroup is nested below a top-level
/// cpuset, `name` is empty or at least 24 bytes long, or the kernel is 6.15 or later. The caller
/// then falls back to a locked name copy. Any context, no caller-held lock; does not sleep.
pub fn current_cpuset_name_matches(name: &CStr, prefix: bool) -> Option<bool> {
    match cpuset_query(name, Some(prefix)) {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// The C boundary of both cpuset name queries: the cache alone with `Some(prefix)`, or the
/// exact comparison with its locked path fallback with `None`.
fn cpuset_query(name: &CStr, cache_only: Option<bool>) -> i32 {
    // SAFETY: current is live and name is terminated; both helpers take their own RCU section
    // and, when they copy a name, kernfs rename protection.
    unsafe {
        match cache_only {
            Some(prefix) => bindings::shim_cpuset_name_match(name.as_char_ptr(), prefix),
            None => i32::from(bindings::shim_current_css_name_eq(
                bindings::cgroup_subsys_id_cpuset_cgrp_id,
                name.as_char_ptr(),
            )),
        }
    }
}

/// A cgroup subsystem (`struct cgroup_subsys`), borrowed for one hook call.
#[repr(transparent)]
pub struct Subsys(Opaque<bindings::cgroup_subsys>);

impl Subsys {
    /// Borrows a subsystem for a hook adapter.
    ///
    /// # Safety
    ///
    /// `ptr` is aligned, non-NULL and live for `'a`.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::cgroup_subsys) -> &'a Self {
        // SAFETY: the caller guarantees the object and lifetime; Opaque is transparent.
        unsafe { &*ptr.cast() }
    }

    /// Whether this is the CPU controller (`ss->id == cpu_cgrp_id`).
    pub fn is_cpu(&self) -> bool {
        // SAFETY: the borrow keeps the subsystem live; its id is set at boot and never changes.
        let id = unsafe { (*self.0.get()).id };
        id == bindings::cgroup_subsys_id_cpu_cgrp_id as crate::ffi::c_int
    }
}

/// The tasks of one cgroup migration (`struct cgroup_taskset`), borrowed for one hook call.
#[repr(transparent)]
pub struct Taskset(Opaque<bindings::cgroup_taskset>);

impl Taskset {
    /// Borrows a migration taskset for a hook adapter.
    ///
    /// # Safety
    ///
    /// `ptr` is aligned, non-NULL and live for `'a`, with the cgroup migration locks held, so
    /// that its tasks and their destination css stay live.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::cgroup_taskset) -> &'a Self {
        // SAFETY: the caller guarantees the object, locks and lifetime; Opaque is transparent.
        unsafe { &*ptr.cast() }
    }

    /// Iterates over the migrating tasks with their destination css (C
    /// `cgroup_taskset_first`/`cgroup_taskset_next`).
    ///
    /// The cursor lives in the taskset, as in C: starting a second iteration restarts it, so
    /// two interleaved iterations disturb each other's sequence (wrong, but not undefined
    /// behaviour).
    pub fn tasks(&self) -> impl Iterator<Item = (&crate::task::Task, &Css)> {
        TasksetTasks {
            taskset: self,
            started: false,
            done: false,
        }
    }
}

struct TasksetTasks<'a> {
    taskset: &'a Taskset,
    started: bool,
    done: bool,
}

impl<'a> Iterator for TasksetTasks<'a> {
    type Item = (&'a crate::task::Task, &'a Css);

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let mut css = core::ptr::null_mut();
        let raw = self.taskset.0.get();
        // SAFETY: the hook caller holds the migration locks for 'a, which keep the taskset, its
        // tasks and their css live; the cursor is the taskset's own, as in C.
        unsafe {
            let task = if self.started {
                bindings::cgroup_taskset_next(raw, &mut css)
            } else {
                bindings::cgroup_taskset_first(raw, &mut css)
            };
            self.started = true;
            if task.is_null() || css.is_null() {
                self.done = true;
                return None;
            }
            Some((crate::task::Task::from_raw(task), &*css.cast::<Css>()))
        }
    }
}

/// A cgroup subsystem state (`struct cgroup_subsys_state`), borrowed while its cgroup is live.
#[repr(transparent)]
pub struct Css(Opaque<bindings::cgroup_subsys_state>);

impl Css {
    /// Writes the path of the css's cgroup from the hierarchy root into `buf` and returns it,
    /// without the NUL (C `kernfs_path_from_node(css->cgroup->kn, NULL, ..)`).
    ///
    /// `None` when the path does not fit, with its NUL, or the lookup fails.
    pub fn kernfs_path<'b>(&self, buf: &'b mut [u8]) -> Option<&'b [u8]> {
        if buf.is_empty() {
            return None;
        }
        let (out, cap) = (buf.as_mut_ptr().cast(), buf.len());
        // SAFETY: the borrow keeps the css and its cgroup live; C writes at most cap bytes into
        // the exclusive buffer and takes kernfs's rename lock.
        let len = unsafe { bindings::css_kernfs_path(self.0.get(), out, cap) };
        let len = usize::try_from(len).ok()?;
        if len >= buf.len() {
            return None;
        }
        Some(&buf[..len])
    }
}

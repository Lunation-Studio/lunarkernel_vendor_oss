// SPDX-License-Identifier: GPL-2.0

//! Cgroup references, a rename-safe current-cpuset name query and cgroup v1 [`files`].

use crate::bindings;
use core::ffi::CStr;
use core::ptr::NonNull;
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

    /// The address of the C memcg, for reading fields that lunar does not wrap.
    ///
    /// ```ignore
    /// // C: slot = &memcg->android_oem_data1[0];
    /// let slot = unsafe { core::ptr::addr_of_mut!((*memcg.as_ptr()).android_oem_data1[0]) };
    /// ```
    pub fn as_ptr(&self) -> *mut bindings::mem_cgroup {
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
        unsafe { CStr::from_bytes_with_nul_unchecked(&bytes[..=end]) }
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
            Some(prefix) => bindings::shim_cpuset_name_match(name.as_ptr().cast(), prefix),
            None => i32::from(bindings::shim_current_css_name_eq(
                bindings::cgroup_subsys_id_cpuset_cgrp_id,
                name.as_ptr().cast(),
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

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Css {
    /// The address of the C css, for reading fields that lunar does not wrap.
    pub fn as_ptr(&self) -> *mut bindings::cgroup_subsys_state {
        self.0.get()
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Css {
    /// Copies the name of the css's cgroup into `buf` and returns it (C `cgroup_name()`).
    ///
    /// The copy is taken under kernfs's rename lock, so a concurrent rename cannot free the name
    /// being read. The root cgroup is named `/`. A name longer than `buf.len() - 1` bytes is
    /// truncated, as C `strscpy()` truncates it; an empty `buf` gives an empty name.
    ///
    /// ```ignore
    /// // C: char name[16];
    /// //    rcu_read_lock();
    /// //    cgroup_name(task_css(current, cpuset_cgrp_id)->cgroup, name, sizeof(name));
    /// //    rcu_read_unlock();
    /// //    bg = !strncmp(name, "background", 10);
    /// let mut name = [0; 16];
    /// let rcu = lunar::sync::rcu::read_lock();
    /// let task = lunar::task::current();
    /// let bg = lunar::cgroup::task_css(&task, SubsysId::Cpuset, &rcu)
    ///     .is_some_and(|css| css.name(&mut name).to_bytes().starts_with(b"background"));
    /// ```
    pub fn name<'b>(&self, buf: &'b mut [u8]) -> &'b CStr {
        if buf.is_empty() {
            return c"";
        }
        let (out, len) = (buf.as_mut_ptr().cast(), buf.len());
        // SAFETY: the borrow keeps the css and its cgroup live; C writes at most len bytes, with
        // the NUL, into the exclusive buffer and takes kernfs's rename lock.
        unsafe { bindings::css_name(self.0.get(), out, len) };
        CStr::from_bytes_until_nul(buf).unwrap_or(c"")
    }
}

/// The css of `task` in the `subsys` hierarchy (C `task_css(task, subsys_id)`), borrowed for the
/// RCU read section; `None` if C returns NULL.
///
/// ```ignore
/// // C: rcu_read_lock(); css = task_css(current, cpuset_cgrp_id); ...; rcu_read_unlock();
/// let rcu = lunar::sync::rcu::read_lock();
/// let css = lunar::cgroup::task_css(&lunar::task::current(), SubsysId::Cpuset, &rcu);
/// ```
pub fn task_css<'a>(
    task: &'a crate::task::Task,
    subsys: SubsysId,
    _rcu: &'a crate::sync::rcu::Guard,
) -> Option<&'a Css> {
    let id = match subsys {
        SubsysId::Cpuset => bindings::cgroup_subsys_id_cpuset_cgrp_id,
    };
    // SAFETY: the task is live for 'a and the RCU read section keeps its css set and the css
    // alive while the guard is borrowed.
    let css = unsafe { bindings::task_css(task.as_ptr(), id as i32) };
    // SAFETY: Css is a transparent wrapper of Opaque; RCU keeps a non-null css alive for 'a.
    unsafe { css.cast::<Css>().as_ref() }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl MemCgroup {
    /// The root memcg (C `root_mem_cgroup`), or `None` before the memory controller is set up.
    ///
    /// The root memcg is never freed, so the borrow has no lifetime limit.
    pub fn root() -> Option<&'static MemCgroup> {
        // SAFETY: root_mem_cgroup is written once during cgroup init and never freed.
        let ptr = unsafe { bindings::memcg_root() };
        // SAFETY: MemCgroup is a transparent wrapper of Opaque; a non-NULL root lives forever.
        unsafe { ptr.cast::<MemCgroup>().as_ref() }
    }

    /// Takes a reference only while the memcg is online (C `css_tryget_online`).
    ///
    /// ```ignore
    /// // C: if (css_tryget_online(&memcg->css)) { ... css_put(&memcg->css); }
    /// if let Some(held) = memcg.tryget_online() { ... }
    /// ```
    pub fn tryget_online(&self) -> Option<MemCgroupRef> {
        // SAFETY: the borrow keeps the memcg live; tryget only adds a reference on success.
        if !unsafe { bindings::memcg_tryget_online(self.as_ptr()) } {
            return None;
        }
        // The reference taken above now belongs to the returned value.
        NonNull::new(self.as_ptr()).map(MemCgroupRef)
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl MemCgroupRef {
    /// Gives up ownership of the reference without putting it.
    pub(crate) fn into_raw(self) -> *mut bindings::mem_cgroup {
        let ptr = self.as_ptr();
        core::mem::forget(self);
        ptr
    }
}

/// The memcg a folio is about to be charged to, from the `android_vh_mem_cgroup_charge` hook.
///
/// The hook caller holds one reference on the current memcg and puts whichever memcg the slot
/// holds once the charge is done.
///
/// ```ignore
/// // C: if (css_tryget_online(&target->css)) { css_put(&(*memcg)->css); *memcg = target; }
/// if let Some(held) = target.tryget_online() {
///     charge.set(held);
/// }
/// ```
#[repr(transparent)]
pub struct Charge(Opaque<*mut bindings::mem_cgroup>);

impl Charge {
    /// Borrows the slot of one hook call.
    ///
    /// # Safety
    ///
    /// `ptr` points to a memcg slot holding a non-NULL memcg with one reference that the caller
    /// owns for `'a`, and the caller puts the slot's memcg when done.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut *mut bindings::mem_cgroup) -> &'a mut Self {
        // SAFETY: the caller guarantees the slot for 'a; Opaque is transparent.
        unsafe { &mut *ptr.cast() }
    }

    /// The memcg the folio will be charged to.
    pub fn memcg(&self) -> &MemCgroup {
        // SAFETY: the slot holds a non-NULL memcg with a reference for this borrow.
        unsafe { MemCgroup::from_raw(*self.0.get()) }
    }

    /// Charges to `memcg` instead, handing its reference to the hook caller.
    pub fn set(&mut self, memcg: MemCgroupRef) {
        let new = memcg.into_raw();
        // SAFETY: the slot is exclusively borrowed; the old reference is put exactly once and
        // the caller will put the new one.
        unsafe {
            let old = core::ptr::replace(self.0.get(), new);
            bindings::shim_memcg_put(old);
        }
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl MemCgroup {
    /// The memcg id (C `mem_cgroup_id()`): 0 for none, else the id that swap and zram record.
    ///
    /// ```ignore
    /// // C: seq_printf(m, "memcg_id  : %u\n", mem_cgroup_id(memcg));
    /// seq_print!(m, "memcg_id  : {}\n", memcg.id());
    /// ```
    pub fn id(&self) -> u16 {
        // SAFETY: the borrow keeps the memcg live; its id is read without a lock in C too.
        unsafe { bindings::memcg_id(self.as_ptr()) }
    }

    /// Whether the memcg is being taken offline or is offline (C `css_is_dying(&memcg->css)`).
    ///
    /// ```ignore
    /// // C: if (css_is_dying(&memcg->css)) continue;
    /// if memcg.is_dying() {
    ///     continue;
    /// }
    /// ```
    pub fn is_dying(&self) -> bool {
        // SAFETY: the borrow keeps the memcg live; the flag is read without a lock in C too.
        unsafe { bindings::memcg_dying(self.as_ptr()) }
    }

    /// A page counter of the memcg, negative transient values read as zero (C
    /// `memcg_page_state()`). Any context; the value is a snapshot.
    ///
    /// ```ignore
    /// // C: nr_anon = memcg_page_state(memcg, NR_ACTIVE_ANON) +
    /// //              memcg_page_state(memcg, NR_INACTIVE_ANON);
    /// let anon = memcg.page_state(PageState::ActiveAnon)
    ///     + memcg.page_state(PageState::InactiveAnon);
    /// ```
    pub fn page_state(&self, item: PageState) -> usize {
        // SAFETY: the borrow keeps the memcg live; the item is a valid node counter and the
        // helper reads the per-memcg counters atomically.
        unsafe { bindings::memcg_node_stat(self.as_ptr(), item as bindings::node_stat_item) }
    }
}

/// The counters that [`MemCgroup::page_state`] reads (C `enum node_stat_item`).
///
/// An exported function takes this type, so a new variant changes that export's CRC.
#[derive(Copy, Clone)]
#[repr(u32)]
pub enum PageState {
    /// Active anonymous pages.
    ActiveAnon = bindings::node_stat_item_NR_ACTIVE_ANON,
    /// Inactive anonymous pages.
    InactiveAnon = bindings::node_stat_item_NR_INACTIVE_ANON,
    /// Active file pages.
    ActiveFile = bindings::node_stat_item_NR_ACTIVE_FILE,
    /// Inactive file pages.
    InactiveFile = bindings::node_stat_item_NR_INACTIVE_FILE,
    /// Refaults of file pages (C `WORKINGSET_REFAULT_FILE`).
    FileRefault = bindings::node_stat_item_WORKINGSET_REFAULT_FILE,
}

impl MemCgroupRef {
    /// Takes a reference to the memcg at `ptr` if it is online (C `css_tryget_online()`), for a
    /// pointer published to RCU readers; `None` for NULL or a memcg that is going offline.
    ///
    /// ```ignore
    /// // C: rcu_read_lock();
    /// // C: memcg = READ_ONCE(published);
    /// // C: if (memcg && css_tryget_online(&memcg->css)) { ... }
    /// // C: rcu_read_unlock();
    /// let rcu = lunar::sync::rcu::read_lock();
    /// // SAFETY: the publisher keeps a reference while the pointer is published.
    /// let held = unsafe { MemCgroupRef::tryget_rcu(published.load(Ordering::Acquire), &rcu) };
    /// ```
    ///
    /// # Safety
    ///
    /// `ptr` is NULL or was read under `rcu` from where it pointed to a memcg that had not been
    /// freed yet: a memcg is freed only an RCU grace period after its last reference goes.
    pub unsafe fn tryget_rcu(
        ptr: *mut bindings::mem_cgroup,
        _rcu: &crate::sync::rcu::Guard,
    ) -> Option<Self> {
        let ptr = NonNull::new(ptr)?;
        // SAFETY: RCU keeps the memcg allocated; tryget only adds a reference while the css
        // is online and its count is above zero.
        if !unsafe { bindings::memcg_tryget_online(ptr.as_ptr()) } {
            return None;
        }
        Some(Self(ptr))
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Css {
    /// The css id (C `css->id`), unique among the live css of its controller; the root's is 1.
    ///
    /// ```ignore
    /// // C: id = css->id;
    /// let id = css.id();
    /// ```
    pub fn id(&self) -> i32 {
        // SAFETY: the borrow keeps the css live; its id is set before it goes online and never
        // changes.
        unsafe { (*self.0.get()).id }
    }
}

#[path = "cgroup/files.rs"]
pub mod files;

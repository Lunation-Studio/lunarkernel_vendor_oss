// SPDX-License-Identifier: GPL-2.0

//! Tasks, current-task queries and the cgroup freezer predicate.
//!
//! [`Task`] is lunar's task type: the same methods on 6.12 and 6.18, whatever the kernel crate
//! of the branch has. [`current()`] returns a token for the running task, which also derefs to
//! its [`Task`]:
//!
//! ```ignore
//! use lunar::task::current;
//!
//! let me = current();
//! pr_info!("pid {} tgid {}\n", me.pid(), me.tgid());
//! if me.group_leader() == &*me {
//!     pr_info!("group leader\n");
//! }
//! ```
//!
//! Current tokens must be used in process context. They are neither `Send` nor `Sync` and store
//! no task pointer: every operation resolves the current task anew. For arbitrary tasks,
//! [`frozen_state`] borrows a live task (normally protected by an `ARef`).

use crate::{
    bindings,
    sync::aref::{
        ARef,
        AlwaysRefCounted, //
    }, //
};
use core::{
    marker::PhantomData,
    ops::Deref,
    ptr::NonNull, //
};
use kernel::{
    str::CStr,
    task::Task as KernelTask, //
};

pub use kernel::task::{
    Kuid,
    Pid, //
};

#[path = "task/user.rs"]
mod user;

pub use user::UserRef;

/// A task (`struct task_struct`).
///
/// A `&Task` is a borrow of a task that stays allocated for the borrow: from [`current()`], from a
/// kernel crate task through [`Task::from_kernel`] (such as a hook argument), from an
/// [`ARef<Task>`](ARef) that holds a reference, or from [`processes`] and [`Task::threads`] under
/// the RCU read lock. A task from the RCU walks may already have exited: its fields stay readable
/// and its reference count stays above zero, but it may not run again. It has the same layout as
/// the kernel crate's task, so converting between the two costs nothing.
#[repr(transparent)]
pub struct Task(KernelTask);

impl Task {
    /// The lunar view of a kernel crate task.
    #[inline]
    pub fn from_kernel(task: &KernelTask) -> &Self {
        // SAFETY: `Task` is a transparent wrapper of `KernelTask`, so the pointer cast keeps
        // the layout, and the returned borrow has the lifetime of the given one.
        unsafe { &*core::ptr::from_ref(task).cast::<Self>() }
    }

    /// The kernel crate view of this task, for interfaces that lunar does not wrap yet.
    #[inline]
    pub fn as_kernel(&self) -> &KernelTask {
        &self.0
    }

    /// The task behind a C `struct task_struct` pointer, for a feature's `ffi/` code that has one
    /// from a C callback or a private structure.
    ///
    /// # Safety
    /// `ptr` points to a task that stays live for `'a` (the caller holds a reference, or the
    /// task cannot exit during `'a`).
    #[inline]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::task_struct) -> &'a Self {
        // SAFETY: the caller keeps the task live for 'a; `Task` and `KernelTask` are
        // transparent wrappers of the C struct.
        unsafe { &*ptr.cast::<Self>() }
    }

    /// The C `struct task_struct` pointer.
    #[inline]
    pub fn as_ptr(&self) -> *mut bindings::task_struct {
        self.0.as_ptr()
    }

    /// The thread ID in the initial PID namespace (`task->pid`).
    #[inline]
    pub fn pid(&self) -> Pid {
        self.0.pid()
    }

    /// The thread group ID in the initial PID namespace (`task->tgid`).
    #[inline]
    pub fn tgid(&self) -> Pid {
        // SAFETY: the borrow keeps the task live, and tgid never changes after fork.
        unsafe { *core::ptr::addr_of!((*self.as_ptr()).tgid) }
    }

    /// The real user ID (`task_uid`).
    #[inline]
    pub fn uid(&self) -> Kuid {
        self.0.uid()
    }

    /// The effective user ID (`task_euid`).
    #[inline]
    pub fn euid(&self) -> Kuid {
        self.0.euid()
    }

    /// Whether a signal is pending for the task.
    #[inline]
    pub fn signal_pending(&self) -> bool {
        self.0.signal_pending()
    }

    /// Wakes the task up if it sleeps (`wake_up_process`).
    #[inline]
    pub fn wake_up(&self) {
        self.0.wake_up()
    }

    /// The scheduling policy (`SCHED_NORMAL`, `SCHED_FIFO`, ...).
    #[inline]
    pub fn policy(&self) -> u32 {
        self.0.policy()
    }

    /// The scheduling priority, sampled with `READ_ONCE` (`task->prio`).
    #[inline]
    pub fn priority(&self) -> i32 {
        TaskExt::priority(&self.0)
    }

    /// The priority without priority inheritance (`task->normal_prio`).
    #[inline]
    pub fn normal_prio(&self) -> i32 {
        self.0.normal_prio()
    }

    /// Changes the nice value, with the scheduler's usual locking.
    #[inline]
    pub fn set_user_nice(&self, nice: i32) {
        self.0.set_user_nice(nice)
    }

    /// Whether the task is frozen or freezing; see [`frozen_state`].
    #[inline]
    pub fn is_frozen(&self) -> bool {
        frozen_state(&self.0)
    }

    /// Whether a freeze is requested or its cgroup is frozen; see [`freezer_state`].
    #[inline]
    pub fn in_freezer(&self) -> bool {
        freezer_state(&self.0)
    }

    /// The CPU controller css id, or `u32::MAX` when there is none.
    #[inline]
    pub fn cpu_css_id(&self) -> u32 {
        TaskExt::cpu_css_id(&self.0)
    }

    /// Takes a reference to the task with thread ID `pid` in the current PID namespace.
    #[inline]
    pub fn by_vpid(pid: Pid) -> Option<ARef<Self>> {
        get_by_vpid(pid).map(Self::from_kernel_ref)
    }

    /// Moves a counted kernel crate task reference to a counted lunar one.
    #[inline]
    fn from_kernel_ref(task: ARef<KernelTask>) -> ARef<Self> {
        let ptr = ARef::into_raw(task);
        // SAFETY: the reference that `task` owned moves to the result; the cast keeps the
        // layout because `Task` is transparent.
        unsafe { ARef::from_raw(ptr.cast()) }
    }
}

impl PartialEq for Task {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_ptr() == other.as_ptr()
    }
}

impl Eq for Task {}

// SAFETY: `Task` has the layout of `KernelTask`, whose reference counting is the task's own
// (`get_task_struct`/`put_task_struct`); this forwards to it.
unsafe impl AlwaysRefCounted for Task {
    #[inline]
    fn inc_ref(&self) {
        <KernelTask as AlwaysRefCounted>::inc_ref(&self.0)
    }

    #[inline]
    unsafe fn dec_ref(obj: NonNull<Self>) {
        // SAFETY: the caller passes a task whose reference count it owns; the cast keeps the
        // layout because `Task` is transparent.
        unsafe { <KernelTask as AlwaysRefCounted>::dec_ref(obj.cast()) }
    }
}

/// Queries that are valid only in current process context.
pub trait CurrentExt {
    /// Current `PF_*` flags, sampled with `READ_ONCE`.
    fn flags(&self) -> u32;

    /// Whether `PF_KSWAPD` is set.
    fn is_kswapd(&self) -> bool {
        self.flags() & bindings::PF_KSWAPD != 0
    }

    /// Current scheduling priority, sampled with `READ_ONCE`.
    fn prio(&self) -> i32;

    /// Compares a `task_lock` protected snapshot of current's comm.
    fn comm_eq(&self, name: &CStr) -> bool;

    /// Compares a `task_lock` protected snapshot of current's group leader's comm.
    fn leader_comm_eq(&self, name: &CStr) -> bool;

    /// Current group leader's `oom_score_adj`, sampled with `READ_ONCE`.
    fn leader_oom_score_adj(&self) -> i16;
}

/// A thread-local token for current-process queries; it owns no saved task pointer.
pub struct Current(PhantomData<*mut ()>);

impl Current {
    /// Creates a token. Call only in process context, including a process-context hook.
    ///
    /// The one exception is reading the running task's IDs (`pid`, `tgid`), which also works in
    /// interrupt context, where they are those of the interrupted task, as with C's `current`.
    pub fn get() -> Self {
        Self(PhantomData)
    }
}

impl Current {
    /// The group leader of the running task (`current->group_leader`).
    ///
    /// The group leader of a running task never changes (`exec` changes it only for threads
    /// that are already exiting), so the borrow stays valid while the token lives.
    #[inline]
    pub fn group_leader(&self) -> &Task {
        let current = KernelTask::current_raw();
        // SAFETY: current is live in this context, and its group_leader never changes while it
        // runs (de_thread rewrites it only for exiting threads), so the leader stays live for
        // the token's borrow.
        unsafe { Task::from_raw((*current).group_leader) }
    }
}

impl Deref for Current {
    type Target = Task;

    /// The running task.
    #[inline]
    fn deref(&self) -> &Task {
        // SAFETY: current is live while this context runs, and the token is neither `Send` nor
        // `Sync`, so the borrow cannot leave the context.
        unsafe { Task::from_raw(KernelTask::current_raw()) }
    }
}

impl CurrentExt for Current {
    fn flags(&self) -> u32 {
        // SAFETY: reads current, stores no pointer, and requires no caller-held lock.
        unsafe { bindings::shim_current_flags() }
    }

    fn prio(&self) -> i32 {
        // SAFETY: READ_ONCE of current's priority, no caller-held lock required.
        unsafe { bindings::shim_current_prio() }
    }

    fn comm_eq(&self, name: &CStr) -> bool {
        // SAFETY: name is live and terminated; the helper takes task_lock internally.
        unsafe { bindings::shim_current_comm_eq(name.as_char_ptr(), false) }
    }

    fn leader_comm_eq(&self, name: &CStr) -> bool {
        // SAFETY: current keeps its leader alive; the helper snapshots under task_lock.
        unsafe { bindings::shim_current_comm_eq(name.as_char_ptr(), true) }
    }

    fn leader_oom_score_adj(&self) -> i16 {
        // SAFETY: current keeps its group leader and signal alive.
        unsafe { bindings::shim_current_leader_oom_score_adj() }
    }
}

/// Obtains a current-process query token, using the same source on both branches.
pub fn current() -> Current {
    Current::get()
}

/// The current task's PID. Call in process context.
pub fn current_pid() -> i32 {
    kernel::current!().pid()
}

/// Takes a task reference by PID in the current PID namespace, with zero meaning current.
#[inline]
pub fn get_by_vpid_or_current(pid: i32) -> Option<ARef<KernelTask>> {
    if pid == 0 {
        let _rcu = crate::sync::rcu::read_lock();
        return Some(ARef::from(&**kernel::current!()));
    }
    get_by_vpid(pid)
}

/// Takes a task reference by PID in the current PID namespace, with no special PID values.
#[inline(always)]
pub fn get_by_vpid(pid: i32) -> Option<ARef<KernelTask>> {
    use crate::sync::rcu;
    use kernel::bindings as raw;

    let _rcu = rcu::read_lock();
    // SAFETY: The RCU guard keeps the pid lookup live; the helper returns NULL when current has
    // no PID namespace left, and get_pid_task accepts NULL. get_pid_task takes one reference.
    let ptr = unsafe { raw::get_pid_task(bindings::pid_by_vpid(pid), raw::pid_type_PIDTYPE_PID) };
    // SAFETY: Task is transparent and each nonnull result owns exactly one task reference.
    NonNull::new(ptr.cast()).map(|task| unsafe { ARef::from_raw(task) })
}

/// The current task's raw subjective UID, including `override_creds`, without namespace mapping.
#[inline]
pub fn current_uid() -> u32 {
    let current = kernel::current!().as_ptr();
    // SAFETY: only current can replace its subjective credentials, and the credentials are
    // immutable while published. Take the same pointer snapshot as current_cred(), then read
    // uid while both current and its credentials remain live. Task::uid uses real_cred instead.
    unsafe {
        (*core::ptr::read_volatile(core::ptr::addr_of!((*current).cred)))
            .uid
            .val
    }
}

/// Tests freezing, `TASK_FROZEN`, the default cgroup's `CGRP_FREEZE`, or cgroup frozen state.
///
/// The borrowed task must remain live (e.g. the caller holds `ARef<Task>`). The helper obtains
/// RCU itself and does not sleep. Kernel threads omit the `CGRP_FREEZE` test.
pub fn frozen_state(task: &KernelTask) -> bool {
    // SAFETY: the reference keeps task alive; the helper handles RCU for its cgroup.
    unsafe { bindings::shim_frozen_state(task.as_ptr()) }
}

/// Scheduling operations on a borrowed task, without exposing shared task fields.
pub trait TaskExt {
    /// READ_ONCE of the task's scheduling priority.
    fn priority(&self) -> i32;

    /// The task's CPU-controller css id, or u32::MAX when absent. Takes RCU internally.
    fn cpu_css_id(&self) -> u32;

    /// Applies the stock post-fork timer-slack defaults through shared C stores.
    fn fix_timer_slack(&self);

    /// Selects the kernel's FIFO-low priority. The caller must have policy authority.
    fn sched_set_fifo_low(&self);

    /// Changes user nice using the kernel's normal scheduler locking.
    fn set_user_nice(&self, nice: i32);
}

impl TaskExt for KernelTask {
    fn priority(&self) -> i32 {
        // SAFETY: task borrow retains storage; the C helper performs a shared READ_ONCE.
        unsafe { bindings::shim_read_int(core::ptr::addr_of!((*self.as_ptr()).prio)) }
    }

    fn cpu_css_id(&self) -> u32 {
        // SAFETY: task is live; the helper obtains RCU before following cgroup pointers.
        unsafe { bindings::task_cpu_css_id(self.as_ptr()) }
    }

    fn fix_timer_slack(&self) {
        // SAFETY: post-fork callers retain the task; C uses READ_ONCE/WRITE_ONCE for sharing.
        unsafe { bindings::task_fix_timer_slack(self.as_ptr()) }
    }

    fn sched_set_fifo_low(&self) {
        // SAFETY: kernel scheduler code obtains its own locks for this live task.
        unsafe { bindings::sched_set_fifo_low(self.as_ptr()) }
    }

    fn set_user_nice(&self, nice: i32) {
        // SAFETY: the kernel validates the range and serializes the live task's state.
        unsafe { bindings::set_user_nice(self.as_ptr(), nice as crate::ffi::c_long) }
    }
}

/// One of six globally reserved android_vendor_data1 words. This is separate from
/// GKI's dynamically allocated task-tail vendor area (and init_task's vendor_data_pad).
/// A claim excludes every other lunar feature until dropped. Existing external
/// owners must be reserved by integration policy before assigning a slot to lunar.
pub struct VendorSlot {
    index: u32,
}

static VENDOR_SLOTS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

impl VendorSlot {
    /// Claims a word in the single vmlinux registry, failing on collisions.
    pub fn claim(index: u32) -> crate::error::Result<Self> {
        use core::sync::atomic::Ordering;
        if index >= 6 {
            return Err(kernel::error::code::EINVAL);
        }
        let bit = 1 << index;
        VENDOR_SLOTS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                if old & bit == 0 {
                    Some(old | bit)
                } else {
                    None
                }
            })
            .map_err(|_| kernel::error::code::EBUSY)?;
        Ok(Self { index })
    }

    /// Reads this reserved word through the kernel's shared-load semantics.
    pub fn get(&self, task: &KernelTask) -> u64 {
        // SAFETY: claim bounds the slot; the task borrow retains the six-word storage.
        unsafe { bindings::task_vendor_read(task.as_ptr(), self.index) }
    }

    /// Writes this reserved word without manufacturing an exclusive task reference.
    pub fn set(&self, task: &KernelTask, value: u64) {
        // SAFETY: the unique claim grants this feature's slot; C implements WRITE_ONCE.
        unsafe { bindings::task_vendor_write(task.as_ptr(), self.index, value) }
    }
}

impl Drop for VendorSlot {
    fn drop(&mut self) {
        VENDOR_SLOTS.fetch_and(!(1 << self.index), core::sync::atomic::Ordering::Release);
    }
}

/// Whether current execution is task context, following the kernel's in_task() macro.
pub fn in_task() -> bool {
    // SAFETY: the helper only samples current CPU context and retains no pointer.
    unsafe { bindings::in_task() }
}

/// Tests a freezer request or cgroup frozen status without including `TASK_FROZEN`.
pub fn freezer_state(task: &KernelTask) -> bool {
    // SAFETY: the borrowed task is live; the helper supplies the cgroup RCU protection.
    unsafe { bindings::task_freezer_state(task.as_ptr()) }
}

/// Samples the raw preemption count of the current execution context.
pub fn preempt_count() -> u32 {
    // SAFETY: sampling the local preemption count has no caller preconditions.
    unsafe { bindings::context_preempt_count() }
}

/// Reports whether interrupts are disabled on the current CPU.
pub fn irqs_disabled() -> bool {
    // SAFETY: sampling local IRQ state has no caller preconditions.
    unsafe { bindings::context_irqs_disabled() }
}

/// A capability of `linux/capability.h`, as [`capable`] tests it.
///
/// Only the listed constants exist, so every value is a valid capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability(u32);

impl Capability {
    /// `CAP_SYS_ADMIN`: the catch-all capability for system administration.
    pub const SYS_ADMIN: Self = Self(bindings::CAP_SYS_ADMIN);

    /// `CAP_SYS_BOOT`: use `reboot(2)` and `kexec_load(2)`.
    pub const SYS_BOOT: Self = Self(bindings::CAP_SYS_BOOT);
}

/// Whether the current task has `cap` in the initial user namespace (C `capable()`).
///
/// Like C, this audits the check through the LSMs and marks the task as having used a
/// privilege (`PF_SUPERPRIV`) when it succeeds. Call in process context.
pub fn capable(cap: Capability) -> bool {
    // SAFETY: cap is one of the listed valid capabilities; capable() reads current's credentials.
    unsafe { bindings::capable(cap.0 as crate::ffi::c_int) }
}

/// Whether the current CPU runs a hardirq, a softirq or an NMI, or has bottom halves disabled
/// (C `in_interrupt()`).
pub fn in_interrupt() -> bool {
    // SAFETY: the helper only samples the current preemption count and retains no pointer.
    unsafe { bindings::in_interrupt() }
}

/// One word of `task_struct.android_oem_data1`, claimed by a feature at build time.
///
/// Only [`oem_slot!`](crate::oem_slot!) creates one: the macro checks the index against the
/// array length and records the claim for the build, which then requires the feature's manifest
/// to list the word in `[kmi] slots`. Two objects of one feature may share a word under one
/// manifest entry. [`VendorSlot`] is the runtime claim on `android_vendor_data1` instead.
pub struct OemSlot {
    index: u32,
}

impl OemSlot {
    /// Use [`oem_slot!`](crate::oem_slot!).
    ///
    /// # Safety
    ///
    /// `index` is below the length of `android_oem_data1`, and a `.rodata.lunar_slots` record of
    /// the same object claims it.
    #[doc(hidden)]
    pub const unsafe fn __new(index: u32) -> Self {
        Self { index }
    }

    /// Reads the word with `READ_ONCE`.
    pub fn get(&self, task: &Task) -> u64 {
        // SAFETY: the index is in bounds and the borrow keeps the task's storage allocated.
        unsafe { bindings::task_oem_read(task.as_ptr(), self.index) }
    }

    /// Writes the word with `WRITE_ONCE`, without an exclusive borrow of the task.
    pub fn set(&self, task: &Task, value: u64) {
        // SAFETY: the build-checked claim grants this word to the feature; C implements
        // WRITE_ONCE, and the borrow keeps the task's storage allocated.
        unsafe { bindings::task_oem_write(task.as_ptr(), self.index, value) }
    }
}

/// The length of `task_struct.android_oem_data1` in this kernel's bindings.
#[doc(hidden)]
pub const __OEM_DATA1_LEN: usize = {
    const fn len<T, const N: usize>(_: fn(&bindings::task_struct) -> &[T; N]) -> usize {
        N
    }
    len(|task| &task.android_oem_data1)
};

const OEM_SLOT_PREFIX: &str = "task_struct.android_oem_data1[";

/// Parses the decimal index of an [`oem_slot!`](crate::oem_slot!) declaration at compile time.
#[doc(hidden)]
pub const fn __oem_slot_index(digits: &str) -> usize {
    let bytes = digits.as_bytes();
    assert!(
        !bytes.is_empty() && (bytes.len() == 1 || bytes[0] != b'0'),
        "oem_slot! takes a plain decimal index"
    );
    let mut value = 0;
    let mut at = 0;
    while at < bytes.len() {
        assert!(
            bytes[at].is_ascii_digit(),
            "oem_slot! takes a plain decimal index"
        );
        value = value * 10 + (bytes[at] - b'0') as usize;
        at += 1;
    }
    value
}

/// The length of the `.rodata.lunar_slots` record for `digits`, with its NUL.
#[doc(hidden)]
pub const fn __oem_slot_record_len(digits: &str) -> usize {
    OEM_SLOT_PREFIX.len() + digits.len() + 2
}

/// The `.rodata.lunar_slots` record `task_struct.android_oem_data1[<digits>]\0`.
#[doc(hidden)]
pub const fn __oem_slot_record<const N: usize>(digits: &str) -> [u8; N] {
    let mut out = [0; N];
    let mut at = 0;
    let mut index = 0;
    while index < OEM_SLOT_PREFIX.len() {
        out[at] = OEM_SLOT_PREFIX.as_bytes()[index];
        at += 1;
        index += 1;
    }
    index = 0;
    while index < digits.len() {
        out[at] = digits.as_bytes()[index];
        at += 1;
        index += 1;
    }
    out[at] = b']';
    assert!(at + 2 == N);
    out
}

/// Declares a static [`OemSlot`] for one word of `task_struct.android_oem_data1`.
///
/// ```ignore
/// lunar::oem_slot! { static SLOT = task_struct.android_oem_data1[5]; }
/// // C: WRITE_ONCE(task->android_oem_data1[5], value);
/// SLOT.set(task, value);
/// ```
///
/// The index is a plain decimal literal. The build fails when it is not below the array length
/// of this kernel's `task_struct`. The macro also puts the NUL-terminated string
/// `task_struct.android_oem_data1[<index>]` (for example `task_struct.android_oem_data1[5]`)
/// into the section `.rodata.lunar_slots` of the object; the final link merges that section
/// into `.rodata`. The build reads these records and requires each one in the `[kmi] slots` of
/// the feature's manifest, so the claim goes through the cross-feature and stock slot checks.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! oem_slot {
    ($(#[$meta:meta])* $vis:vis static $name:ident = task_struct.android_oem_data1[$index:tt];) => {
        $(#[$meta])*
        $vis static $name: $crate::task::OemSlot = {
            const INDEX: usize = $crate::task::__oem_slot_index(stringify!($index));
            const _: () = assert!(
                INDEX < $crate::task::__OEM_DATA1_LEN,
                "oem_slot!: index out of task_struct.android_oem_data1"
            );
            #[used(compiler)]
            #[link_section = ".rodata.lunar_slots"]
            static RECORD: [u8; $crate::task::__oem_slot_record_len(stringify!($index))] =
                $crate::task::__oem_slot_record(stringify!($index));
            // SAFETY: INDEX is below the array length, and RECORD claims the word for the build's
            // slot check.
            unsafe { $crate::task::OemSlot::__new(INDEX as u32) }
        };
    };
}

/// Iterates over all processes (thread group leaders), as C `for_each_process`.
///
/// The RCU read lock that `rcu` proves keeps every returned task allocated; a task may exit
/// during the walk (see [`Task`]). Combine with [`Task::threads`] for
/// `for_each_process_thread`:
///
/// ```ignore
/// let rcu = lunar::sync::rcu::read_lock();
/// for task in task::processes(&rcu).flat_map(|leader| leader.threads(&rcu)) {
///     // ...
/// }
/// ```
pub fn processes(rcu: &crate::sync::rcu::Guard) -> impl Iterator<Item = &Task> {
    Processes {
        at: core::ptr::null_mut(),
        done: false,
        _guard: rcu,
    }
}

/// Looks up the task with thread ID `pid` in the current PID namespace, as C
/// `find_task_by_vpid()`. It returns `None` when the current task has no PID namespace left (an
/// exiting thread after it was reaped, for example in a hook of its last context switch).
///
/// The task is borrowed for the RCU read lock that `rcu` proves, which keeps it allocated; it may
/// already have exited (see [`Task`]). Take a reference with [`Task::try_get`] to keep it past
/// the read lock:
///
/// ```ignore
/// let task = {
///     let rcu = lunar::sync::rcu::read_lock();
///     task::find_by_vpid(&rcu, pid).and_then(Task::try_get)
/// };
/// ```
///
/// The C equivalent:
///
/// ```c
/// rcu_read_lock();
/// p = find_task_by_vpid(pid);
/// if (p)
///         p = tryget_task_struct(p);
/// rcu_read_unlock();
/// ```
#[inline]
pub fn find_by_vpid(_rcu: &crate::sync::rcu::Guard, pid: Pid) -> Option<&Task> {
    // SAFETY: the guard holds the RCU read lock, which the PID hash lookup requires; the helper
    // returns NULL when current has no PID namespace left (an exiting thread after it was
    // reaped). RCU keeps a found task_struct allocated for the borrow of the guard, and `Task` is
    // a transparent wrapper of the C struct.
    unsafe { bindings::task_by_vpid(pid).cast::<Task>().as_ref() }
}

struct Processes<'g> {
    at: *mut bindings::task_struct,
    done: bool,
    _guard: &'g crate::sync::rcu::Guard,
}

impl<'g> Iterator for Processes<'g> {
    type Item = &'g Task;

    fn next(&mut self) -> Option<&'g Task> {
        if self.done {
            return None;
        }
        // SAFETY: the guard holds the RCU read lock for 'g, which keeps the task list entries
        // and the last returned task allocated; NULL starts at init_task.
        let next = unsafe { bindings::process_next(self.at) };
        if next.is_null() {
            self.done = true;
            return None;
        }
        self.at = next;
        // SAFETY: RCU keeps the task_struct allocated and its usage count above zero for 'g.
        Some(unsafe { Task::from_raw(next) })
    }
}

struct Threads<'g> {
    leader: &'g Task,
    at: *mut bindings::task_struct,
    done: bool,
    _guard: &'g crate::sync::rcu::Guard,
}

impl<'g> Iterator for Threads<'g> {
    type Item = &'g Task;

    fn next(&mut self) -> Option<&'g Task> {
        if self.done {
            return None;
        }
        // SAFETY: the guard holds the RCU read lock for 'g; the task's signal_struct is freed
        // only with the task_struct, after a grace period, and NULL starts at the first thread.
        let next = unsafe { bindings::thread_next(self.leader.as_ptr(), self.at) };
        if next.is_null() {
            self.done = true;
            return None;
        }
        self.at = next;
        // SAFETY: RCU keeps the task_struct allocated and its usage count above zero for 'g.
        Some(unsafe { Task::from_raw(next) })
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Task {
    /// The CPU that the task runs on now, if that CPU is online (`task_cpu` with `on_cpu`).
    ///
    /// Racy, as in C: the task may stop or migrate right after the check.
    pub fn running_cpu(&self) -> Option<u32> {
        // SAFETY: the borrow keeps the task allocated; the helper reads scalars with READ_ONCE.
        let cpu = unsafe { bindings::task_running_cpu(self.as_ptr()) };
        u32::try_from(cpu).ok()
    }

    /// Whether this is the task that runs the caller (`task == current`).
    ///
    /// A pointer comparison only, valid in any context, including hardirq handlers and IPI
    /// callbacks, where `current` is the interrupted task.
    pub fn is_current(&self) -> bool {
        self.as_ptr() == KernelTask::current_raw()
    }

    /// Iterates over the threads of this task's thread group, as C `for_each_thread`.
    ///
    /// The RCU read lock that `rcu` proves keeps every returned task allocated; a thread may exit
    /// during the walk (see [`Task`]).
    pub fn threads<'g>(
        &'g self,
        rcu: &'g crate::sync::rcu::Guard,
    ) -> impl Iterator<Item = &'g Task> {
        Threads {
            leader: self,
            at: core::ptr::null_mut(),
            done: false,
            _guard: rcu,
        }
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Task {
    /// Takes a reference to this task unless its last one is already gone, as C
    /// `tryget_task_struct()`; dropping the result is `put_task_struct()`.
    ///
    /// Under the read lock of an RCU walk or [`find_by_vpid`], the reference that the task list
    /// holds is dropped only after the lock, so this takes the reference that keeps such a task
    /// past the read lock. It returns `None` only for a task whose last reference is already gone,
    /// which other RCU-protected pointers to a task can reach.
    #[inline]
    pub fn try_get(&self) -> Option<ARef<Self>> {
        // SAFETY: the borrow keeps the task allocated; the helper increments its usage count only
        // when it is not zero, and a non-null result carries that reference, which the `ARef`
        // owns.
        unsafe {
            NonNull::new(bindings::tryget_task_struct(self.as_ptr()).cast::<Self>())
                .map(|task| ARef::from_raw(task))
        }
    }
}

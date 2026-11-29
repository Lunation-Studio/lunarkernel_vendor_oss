// SPDX-License-Identifier: GPL-2.0

//! The stable `lunar` interface, written out as types.
//!
//! Every `const _` below names one lunar item with its full type. The module builds on a
//! branch only if each item has that type there, so a kernel crate change that lunar fails to
//! absorb breaks this build instead of a feature's. The module uses only `lunar::` paths, as
//! every feature should.
//!
//! At load time it looks the running task up by PID (counted, and borrowed under RCU with a
//! reference taken from the borrow), compares it with `current()` and its group leader, checks
//! its user, takes a plain global spinlock, walks the task list and the device tree, runs a function on its own CPU (and on every
//! online CPU when the kernel has `LUNAR_AFFINITY_SNAPSHOT`), writes a distinct value into its
//! OEM slot and reads it back, creates `/proc/lunar_api/snapshot` (a `Snapshot` file, which
//! manifest.toml checks after boot) and `/proc/lunar_api/hooks` (a `Show` file), keeps two vendor
//! hooks and a reboot notifier attached, pins itself and prints `lunar_api: ok`.
//!
//! The QEMU section in tests/compare/rust/lunar_api reads both files, moves its shell between
//! cpu cgroups so that the cgroup attach hook records the path, and checks that `rmmod lunar_api`
//! fails; the reboot notifier prints `lunar_api: reboot event PowerOff` when QEMU powers off.
//!
//! `lunar_api_final.rs` and `lunar_api_permanent.rs` check the `module!` forms with restricted
//! hooks, `modinfo` and `permanent: true`.

use core::sync::atomic::{
    AtomicBool,
    AtomicU64,
    AtomicU8,
    AtomicUsize,
    Ordering, //
};
use lunar::{
    alloc::{
        AllocError,
        Flags,
        KBox,
        KVec, //
    },
    cgroup::{
        Css,
        Subsys,
        Taskset, //
    },
    error::{
        code,
        from_err_ptr,
        to_result,
        Error, //
    },
    marker::NotThreadSafe,
    mm::{
        PAGE_SHIFT,
        PAGE_SIZE, //
    },
    notifier::{
        RebootEvent,
        RebootNotifier,
        RebootObserver, //
    },
    of::Node,
    prelude::*,
    procfs::{
        seq_print,
        Dir,
        ProcFile,
        ReadMode,
        SeqFile, //
    },
    sync::{
        aref::ARef,
        rcu,
        Arc,
        ArcBorrow,
        IrqSaveGuard,
        Mutex,
        MutexGuard,
        SpinLock,
        SpinLockGuard,
        StaticSpin, //
    },
    task::{
        current,
        Capability,
        Current,
        Kuid,
        OemSlot,
        Pid,
        Task,
        UserRef, //
    },
    uaccess::{
        UserPtr,
        UserSlice, //
    },
    vendor_hook::Registration, //
};

#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
use lunar::cpu::OnlineCpus;

// Tasks.
const _: fn(&Task) -> Pid = Task::pid;
const _: fn(&Task) -> Pid = Task::tgid;
const _: fn(&Task) -> Kuid = Task::uid;
const _: fn(&Task) -> Kuid = Task::euid;
const _: fn(&Task) -> u32 = Task::policy;
const _: fn(&Task) -> i32 = Task::priority;
const _: fn(&Task) -> i32 = Task::normal_prio;
const _: fn(&Task, i32) = Task::set_user_nice;
const _: fn(&Task) -> bool = Task::signal_pending;
const _: fn(&Task) = Task::wake_up;
const _: fn(&Task) -> bool = Task::is_frozen;
const _: fn(&Task) -> bool = Task::in_freezer;
const _: fn(&Task) -> u32 = Task::cpu_css_id;
const _: fn(&Task, &Task) -> bool = <Task as PartialEq>::eq;
const _: fn(Pid) -> Option<ARef<Task>> = Task::by_vpid;
const _: fn(&Task) -> *mut lunar::raw::bindings::task_struct = Task::as_ptr;
const _: fn() -> Current = current;
const _: for<'a> fn(&'a Current) -> &'a Task = Current::group_leader;
const _: for<'a> fn(&'a Current) -> &'a Task = <Current as core::ops::Deref>::deref;
const _: fn(&Task) -> Option<u32> = Task::running_cpu;
const _: fn(&Task) -> bool = Task::is_current;
const _: fn(Capability) -> bool = lunar::task::capable;
const _: Capability = Capability::SYS_ADMIN;
const _: Capability = Capability::SYS_BOOT;
const _: fn() -> u32 = lunar::time::boot_ms;
const _: fn() -> bool = lunar::task::in_interrupt;
const _: fn(&OemSlot, &Task) -> u64 = OemSlot::get;
const _: fn(&OemSlot, &Task, u64) = OemSlot::set;
const _: fn(&Task) -> Option<ARef<Task>> = Task::try_get;
const _: for<'r> fn(&'r rcu::Guard, Pid) -> Option<&'r Task> = lunar::task::find_by_vpid;
const _: fn(Kuid) -> Option<UserRef> = UserRef::find;
const _: fn(&Task) -> UserRef = UserRef::from_task;
const _: fn(&UserRef) -> Kuid = UserRef::uid;

fn _processes(rcu: &rcu::Guard) -> impl Iterator<Item = &Task> {
    lunar::task::processes(rcu)
}

fn _threads<'g>(task: &'g Task, rcu: &'g rcu::Guard) -> impl Iterator<Item = &'g Task> {
    task.threads(rcu)
}

// One word of task_struct.android_oem_data1, claimed in manifest.toml.
lunar::oem_slot! {
    static SLOT = task_struct.android_oem_data1[0];
}

// Cgroups.
const _: fn(&Subsys) -> bool = Subsys::is_cpu;
const _: for<'b> fn(&Css, &'b mut [u8]) -> Option<&'b [u8]> = Css::kernfs_path;

fn _tasks(taskset: &Taskset) -> impl Iterator<Item = (&Task, &Css)> {
    taskset.tasks()
}

// CPUs.
const _: fn(u32, &fn()) -> Result = lunar::cpu::call_on;
const _: fn() -> IrqSaveGuard = IrqSaveGuard::new;

#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
const _: fn(&OnlineCpus, &fn()) -> Result = OnlineCpus::on_each;

#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
const _: fn(&OnlineCpus) -> bool = OnlineCpus::all_present;

// Modules, logs, memory, proc and sysfs.
const _: fn(&'static ThisModule) = lunar::module::pin;
const _: fn(&CStr) -> ! = lunar::log::panic;
const _: fn() -> usize = lunar::mm::stat::totalram_pages;
const _: lunar::procfs::ReadMode = lunar::procfs::ReadMode::Snapshot;
const _: lunar::sysfs::Parent<'static> = lunar::sysfs::Parent::Fs;

// Device tree.
const _: fn(&Node, &CStr) -> bool = Node::property_present;
const _: fn(&Node, &CStr) -> bool = Node::is_compatible;

fn _nodes() -> impl Iterator<Item = Node> {
    Node::all()
}

// Reboot notifiers.
struct RebootLog;

impl RebootObserver for RebootLog {
    fn reboot(&self, event: RebootEvent) {
        pr_info!("reboot event {:?}\n", event);
    }
}

const _: fn(RebootLog) -> Result<RebootNotifier<RebootLog>> = RebootNotifier::new;
const _: fn(c_ulong) -> RebootEvent = RebootEvent::Other;

// Vendor hooks, attached for as long as the module is loaded.
struct Calls(AtomicU64);

static CALLS: Calls = Calls(AtomicU64::new(0));

/// The cpu cgroup that the attach hook last saw the writing task enter, as `kernfs_path` gives
/// it. The hook runs under `cgroup_mutex`, so two records never overlap.
struct Attach {
    len: AtomicUsize,
    path: [AtomicU8; 64],
}

static ATTACH: Attach = Attach {
    len: AtomicUsize::new(0),
    path: [const { AtomicU8::new(0) }; 64],
};

impl Attach {
    fn record(&self, path: &[u8]) {
        for (cell, byte) in self.path.iter().zip(path) {
            cell.store(*byte, Ordering::Relaxed);
        }
        self.len
            .store(path.len().min(self.path.len()), Ordering::Release);
    }
}

lunar::vendor_hook! {
    /// `android_vh_cgroup_attach(struct cgroup_subsys *ss, struct cgroup_taskset *tset)`.
    struct CgroupAttach: android_vh_cgroup_attach(data: &Attach, ss, tset) => on_cgroup_attach;
}

fn on_cgroup_attach(data: &Attach, ss: &Subsys, tset: &Taskset) {
    if !ss.is_cpu() {
        return;
    }
    for (task, css) in tset.tasks() {
        let mut buf = [0; 64];
        match css.kernfs_path(&mut buf) {
            Some(path) if task.is_current() => data.record(path),
            _ => {}
        }
    }
}

lunar::vendor_hook! {
    /// `android_vh_is_fpsimd_save(struct task_struct *prev, struct task_struct *next)`.
    struct FpsimdSave: android_vh_is_fpsimd_save(data: &Calls, prev, next) => on_fpsimd_save;
}

fn on_fpsimd_save(data: &Calls, prev: &Task, _next: &Task) {
    if prev.is_current() {
        data.0.fetch_add(1, Ordering::Relaxed);
    }
}

// Proc files.

/// The whole contents of `/proc/lunar_api/snapshot`. `READ_MAX` is its exact length, so the file
/// has no NUL padding and `stat` reports this length.
const SNAPSHOT: &[u8] = b"lunar_api snapshot 0123456789\n";

struct SnapshotFile;

static SNAPSHOT_FILE: SnapshotFile = SnapshotFile;

impl ProcFile for SnapshotFile {
    const READ_MODE: ReadMode = ReadMode::Snapshot;
    const READ_MAX: usize = SNAPSHOT.len();

    fn read(&self, buf: &mut [u8]) -> Result<usize> {
        let len = SNAPSHOT.len().min(buf.len());
        buf[..len].copy_from_slice(&SNAPSHOT[..len]);
        Ok(len)
    }
}

/// `/proc/lunar_api/hooks`: `attach=<path> fpsimd=<bool>`, the cgroup that the attach hook
/// recorded (`none` before the first move) and whether the FP/SIMD save hook has run.
struct HookFile;

static HOOK_FILE: HookFile = HookFile;

impl ProcFile for HookFile {
    fn show(&self, seq: &SeqFile) -> Result {
        let mut path = [0; 64];
        let len = ATTACH.len.load(Ordering::Acquire).min(path.len());
        for (byte, cell) in path.iter_mut().zip(&ATTACH.path).take(len) {
            *byte = cell.load(Ordering::Relaxed);
        }
        let path = match core::str::from_utf8(&path[..len]) {
            Ok("") | Err(_) => "none",
            Ok(path) => path,
        };
        let fpsimd = CALLS.0.load(Ordering::Relaxed) > 0;
        seq_print!(seq, "attach={} fpsimd={}\n", path, fpsimd);
        Ok(())
    }
}

// User-space memory.
const _: fn(usize) -> UserPtr = UserPtr::from_addr;
const _: fn(*mut c_void) -> UserPtr = UserPtr::from_ptr;
const _: fn(UserPtr) -> usize = UserPtr::addr;
const _: fn(UserPtr) -> bool = UserPtr::is_null;
const _: fn(UserPtr) -> *mut c_void = UserPtr::as_mut_ptr;
const _: fn(UserPtr) -> *const c_void = UserPtr::as_const_ptr;
const _: fn(UserPtr, usize) -> UserPtr = UserPtr::wrapping_byte_add;
const _: fn(UserPtr, usize) -> UserSlice = UserPtr::slice;
const _: fn(UserPtr) -> Result<u64> = UserPtr::read::<u64>;
const _: fn(UserPtr, &u64) -> Result = UserPtr::write::<u64>;
const _: fn(UserSlice) -> lunar::uaccess::UserSliceReader = UserSlice::reader;
const _: fn(UserSlice) -> lunar::uaccess::UserSliceWriter = UserSlice::writer;

// Plain data that can cross the user-space boundary.
fn _plain<T: lunar::transmute::AsBytes + lunar::transmute::FromBytes>() {}

const _: fn() = _plain::<u64>;

// Strings.
const _: fn(core::fmt::Arguments<'_>) -> Result<lunar::str::CString> =
    lunar::str::CString::try_from_fmt;

fn _cstring(name: &lunar::str::CString) -> &CStr {
    name
}

// Errors.
const _: Error = code::EINVAL;
const _: fn(Error) -> c_int = Error::to_errno;
const _: fn(c_int) -> Error = Error::from_errno;
const _: fn(c_int) -> Result = to_result;
const _: fn(*mut c_void) -> Result<*mut c_void> = from_err_ptr::<c_void>;

// Allocation.
const _: Flags = GFP_KERNEL;
const _: fn(u32, Flags) -> core::result::Result<KBox<u32>, AllocError> = KBox::<u32>::new;
const _: fn() -> KVec<u32> = KVec::<u32>::new;

const _: fn(u32, Flags) -> core::result::Result<lunar::alloc::KVBox<u32>, AllocError> =
    lunar::alloc::KVBox::<u32>::new;

// Page geometry and C types.
const _: () = assert!(PAGE_SIZE == 1 << PAGE_SHIFT);
const _: () = assert!(lunar::mm::PAGE_MASK == !(PAGE_SIZE - 1));
const _: () = assert!(size_of::<c_long>() == size_of::<usize>());

// Synchronisation.
fn _mutex(mutex: &Mutex<u32>) -> MutexGuard<'_, u32> {
    mutex.lock()
}

fn _spinlock(lock: &SpinLock<u32>) -> SpinLockGuard<'_, u32> {
    lock.lock()
}

fn _arc(arc: &Arc<u32>) -> ArcBorrow<'_, u32> {
    arc.as_arc_borrow()
}

fn _unique(value: u32) -> Result<Arc<u32>> {
    Ok(lunar::sync::UniqueArc::new(value, GFP_KERNEL)?.into())
}

fn _condvar(condvar: &lunar::sync::CondVar) {
    condvar.notify_all()
}

const _: fn() = lunar::sync::barrier::smp_mb;
const _: fn() = lunar::sync::barrier::smp_wmb;
const _: fn() = lunar::sync::barrier::smp_rmb;

/// A plain global spinlock (`spin_lock()`), taken once at load time.
static PLAIN: StaticSpin<u32> = StaticSpin::new_plain(0);

const _: fn(u32) -> StaticSpin<u32> = StaticSpin::<u32>::new_plain;
const _: fn(u32) -> StaticSpin<u32> = StaticSpin::<u32>::new;
const _: fn(u32) -> StaticSpin<u32, true> = StaticSpin::<u32, true>::new;
const _: fn(&'static StaticSpin<u32>, &'static CStr) -> Result = StaticSpin::<u32>::init;

/// A guard that must stay on the CPU or the task that created it.
struct _Local {
    _not_send: NotThreadSafe,
}

const _: _Local = _Local {
    _not_send: NotThreadSafe,
};

/// Finds the running task in the process and thread lists.
/// Looks this task up by PID under RCU, takes a reference, and checks its user both ways.
fn check_lookup(me: &Task) -> Result {
    let held = {
        let rcu = rcu::read_lock();
        let found = lunar::task::find_by_vpid(&rcu, me.pid()).ok_or(ESRCH)?;
        if found != me {
            return Err(EINVAL);
        }
        found.try_get().ok_or(ESRCH)?
    };
    let user = UserRef::from_task(&held);
    let again = UserRef::find(user.uid()).ok_or(ENOENT)?;
    if user.uid() != me.uid() || again.uid() != user.uid() {
        return Err(EINVAL);
    }
    Ok(())
}

/// Takes the plain lock twice and issues each barrier once.
fn check_sync() -> Result {
    PLAIN.init(c_str!("lunar_api_plain"))?;
    PLAIN.with(|count| *count += 1);
    lunar::sync::barrier::smp_wmb();
    let count = PLAIN.with(|count| *count);
    lunar::sync::barrier::smp_rmb();
    lunar::sync::barrier::smp_mb();
    if count != 1 {
        return Err(EINVAL);
    }
    Ok(())
}

fn check_task_walk(me: &Task) -> Result {
    let rcu = rcu::read_lock();
    let mut found = false;
    for task in lunar::task::processes(&rcu).flat_map(|leader| leader.threads(&rcu)) {
        found |= task.is_current();
    }
    if !found || !me.is_current() || lunar::task::in_interrupt() {
        return Err(EINVAL);
    }
    Ok(())
}

/// Runs a function on this CPU, and on every online CPU when the kernel has
/// `LUNAR_AFFINITY_SNAPSHOT`; each call refuses with IRQs disabled.
fn check_cpus(me: &Task) -> Result {
    let cpu = me.running_cpu().ok_or(EINVAL)?;
    let ran = AtomicBool::new(false);
    lunar::cpu::call_on(cpu, &|| ran.store(true, Ordering::Relaxed))?;
    if !ran.load(Ordering::Relaxed) {
        return Err(EINVAL);
    }
    let irqs = IrqSaveGuard::new();
    let refused = lunar::cpu::call_on(cpu, &|| {});
    drop(irqs);
    if refused != Err(EBUSY) {
        return Err(EINVAL);
    }
    #[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
    check_each_cpu()?;
    Ok(())
}

/// Runs a function on every online CPU under the hotplug read lock: it must run once on each CPU
/// of the online mask copied in the same section and nowhere else. `all_present` must agree with
/// that mask, as every possible CPU of the QEMU guest is present. Then checks the refusal.
#[cfg(CONFIG_LUNAR_AFFINITY_SNAPSHOT)]
fn check_each_cpu() -> Result {
    use lunar::cpumask::{
        CpuId,
        StackCpumask, //
    };
    let calls = core::sync::atomic::AtomicU32::new(0);
    let ran = AtomicU64::new(0);
    let mut online = StackCpumask::new_zero();
    let all_present = lunar::cpu::with_online_cpus(|cpus| -> Result<bool> {
        cpus.copy_mask(&mut online);
        cpus.on_each(&|| {
            let cpu = CpuId::current().as_u32();
            if cpu < u64::BITS {
                ran.fetch_or(1 << cpu, Ordering::Relaxed);
            }
            calls.fetch_add(1, Ordering::Relaxed);
        })?;
        Ok(cpus.all_present())
    })?;
    let (mut want, mut possible) = (0u64, 0u32);
    for cpu in lunar::cpu::possible_cpus() {
        possible += 1;
        if cpu < u64::BITS && online.test(CpuId::from_u32(cpu).ok_or(EINVAL)?) {
            want |= 1 << cpu;
        }
    }
    let weight = online.weight();
    if weight == 0
        || calls.load(Ordering::Relaxed) != weight
        || ran.load(Ordering::Relaxed) != want
        || all_present != (weight == possible)
    {
        return Err(EINVAL);
    }
    let refused = lunar::cpu::with_online_cpus(|online| {
        let irqs = IrqSaveGuard::new();
        let refused = online.on_each(&|| {});
        drop(irqs);
        refused
    });
    if refused != Err(EBUSY) {
        return Err(EINVAL);
    }
    Ok(())
}

/// Writes a value other than the slot's current one, reads it back, then restores the old one.
fn check_slot(me: &Task) -> Result {
    let old = SLOT.get(me);
    SLOT.set(me, !old);
    let new = SLOT.get(me);
    SLOT.set(me, old);
    if new != !old || SLOT.get(me) != old {
        return Err(EINVAL);
    }
    Ok(())
}

/// Walks the device tree and finds the one PSCI node of QEMU's virt machine (which boots with a
/// device tree on both branches); once the walk has ended, it stays ended.
fn check_nodes() -> Result {
    let mut nodes = Node::all();
    let psci = nodes
        .by_ref()
        .filter(|node| node.property_present(c_str!("compatible")))
        .filter(|node| node.is_compatible(c_str!("arm,psci-1.0")))
        .count();
    if psci != 1 || nodes.next().is_some() {
        return Err(EINVAL);
    }
    Ok(())
}

lunar::module! {
    type: LunarApi,
    name: "lunar_api",
    description: "Names every stable lunar interface item with its full type",
}

struct LunarApi {
    _proc: Dir,
    _attach: Registration<CgroupAttach>,
    _fpsimd: Registration<FpsimdSave>,
    _reboot: RebootNotifier<RebootLog>,
}

impl Module for LunarApi {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let me = current();
        let found = Task::by_vpid(me.pid()).ok_or(ESRCH)?;
        if *found != *me || me.group_leader().tgid() != me.tgid() {
            return Err(EINVAL);
        }
        check_task_walk(&me)?;
        check_lookup(&me)?;
        check_sync()?;
        check_cpus(&me)?;
        check_slot(&me)?;
        check_nodes()?;
        let _ = lunar::task::capable(Capability::SYS_BOOT);
        if lunar::mm::stat::totalram_pages() == 0 {
            return Err(EINVAL);
        }
        drop(lunar::sysfs::KObj::from_parent(lunar::sysfs::Parent::Fs)?);
        let mut proc = Dir::new(c_str!("lunar_api"))?;
        proc.add_file(c_str!("snapshot"), 0o444, &SNAPSHOT_FILE)?;
        proc.add_file(c_str!("hooks"), 0o444, &HOOK_FILE)?;
        let state = Self {
            _proc: proc,
            _attach: Registration::new_static(&ATTACH)?,
            _fpsimd: Registration::new_static(&CALLS)?,
            _reboot: RebootNotifier::new(RebootLog)?,
        };
        // Last, after every step that can fail: from here on rmmod fails with EWOULDBLOCK.
        lunar::module::pin(module);
        pr_info!("ok\n");
        Ok(state)
    }
}

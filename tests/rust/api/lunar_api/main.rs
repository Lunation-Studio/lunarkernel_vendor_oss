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
//! online CPU when the kernel has `LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT`), writes a distinct value into its
//! OEM slot and reads it back, creates `/proc/lunar_api/snapshot` (a `Snapshot` file, which
//! manifest.toml checks after boot) and `/proc/lunar_api/hooks` (a `Show` file), keeps two vendor
//! hooks, a reboot notifier and a CPUFreq policy notifier attached, pins itself and prints
//! `lunar_api: ok`.
//!
//! The QEMU section in tests/compare/rust/lunar_api reads both files, moves its shell between
//! cpu cgroups so that the cgroup attach hook records the path, and checks that `rmmod lunar_api`
//! fails; the reboot notifier prints `lunar_api: reboot event PowerOff` when QEMU powers off.
//!
//! `api_final/main.rs` and `api_permanent/main.rs` check the `module!` forms with restricted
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
    block::BlockDevice,
    c_owned::RawSpinLock,
    cgroup::{
        Charge,
        Css,
        MemCgroup,
        MemCgroupRef,
        PageState,
        Subsys,
        Taskset, //
    },
    cpu::{
        PerCpuOffset,
        PerCpuVar,
        PossibleCpu, //
    },
    cpumask::{
        CpuId,
        Cpumask,
        Static, //
    },
    error::{
        code,
        from_err_ptr,
        to_result,
        Error, //
    },
    eventfd::{
        Eventfd,
        EventfdSlot, //
    },
    jump_label::StaticKey,
    kthread::{
        Context,
        KThread,
        ThreadFn, //
    },
    lru::{
        ChargeMover,
        FileWalk,
        Isolated,
        IsolatedFolio,
        List,
        LockedFolio,
        Lruvec,
        Reclaim,
        WalkStats, //
    },
    marker::NotThreadSafe,
    mm::{
        AddressSpace,
        BorrowedPage,
        Folio,
        PgData,
        Scan,
        ScanBalance,
        PAGE_SHIFT,
        PAGE_SIZE, //
    },
    notifier::{
        AtomicHead,
        AtomicNotifier,
        AtomicObserver,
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
        PreemptGuard,
        RawSpin,
        RawSpinGuard,
        RawSpinIrqGuard,
        RawSpinIrqOffGuard,
        SpinLock,
        SpinLockGuard,
        StaticSpin,
        StaticWaitQueue, //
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
    time::{
        Jiffies,
        Msecs, //
    },
    uaccess::{
        UserPtr,
        UserSlice, //
    },
    vendor_hook::Registration,
    workqueue::{
        DelayedWorkFn,
        StaticDelayedWork,
        SystemQueue,
        WorkContext, //
    }, //
};

#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
use lunar::cpu::OnlineCpus;

// Binder.
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
mod binder {
    use core::{
        hint::black_box,
        ops::Deref, //
    };
    use lunar::{
        binder::{
            Alloc,
            Buffer,
            Fresh,
            Node,
            Outgoing,
            Pending,
            Priority,
            Proc,
            ProcGuard,
            ProcList,
            ProcListGuard,
            ProcLocked,
            Procs,
            Thread,
            ThreadLocked,
            Threads,
            Transaction,
            TransactionData,
            TransactionGuard,
            Work,
            Works, //
        },
        prelude::*,
        task::Task,
        vendor_hook::Registration, //
    };

    const _: fn(&Proc) -> i32 = Proc::pid;
    const _: fn(&Proc) -> Option<&Task> = Proc::task;
    const _: for<'a> fn(&'a Proc) -> ProcGuard<'a> = Proc::lock;
    const _: fn(&Proc, Priority) = Proc::set_default_priority;
    const _: fn(&Proc, &Proc) -> bool = <Proc as PartialEq>::eq;

    const _: Priority = Priority {
        policy: lunar::task::policy::FIFO,
        prio: 98,
    };

    const _: fn(&Thread) -> i32 = Thread::pid;
    const _: fn(&Thread) -> &Task = Thread::task;
    const _: fn(&Thread) -> &Proc = Thread::proc;
    const _: fn(&Transaction) -> u32 = Transaction::flags;
    const _: fn(&Transaction) -> bool = Transaction::oneway;
    const _: fn(&Transaction) -> u32 = Transaction::code;
    const _: fn(&Transaction) -> i32 = Transaction::from_tid;
    const _: fn(&Transaction) -> bool = Transaction::need_reply;
    const _: fn(&Transaction) -> u64 = Transaction::vendor_data;
    const _: fn(&Transaction, u64) = Transaction::set_vendor_data;
    const _: for<'a> fn(&'a Transaction) -> TransactionGuard<'a> = Transaction::lock;
    const _: fn(&Fresh) -> u64 = Fresh::vendor_data;
    const _: fn(&Fresh, u64) = Fresh::set_vendor_data;
    const _: fn(&Pending) -> Option<&Buffer> = Pending::buffer;
    const _: fn(&Pending) -> &Transaction = <Pending as Deref>::deref;
    const _: fn(&Outgoing) -> Option<&Transaction> = Outgoing::parent;
    const _: fn(&Outgoing) -> &Pending = <Outgoing as Deref>::deref;

    const _: for<'a> fn(&'a TransactionGuard<'static>) -> Option<&'a Thread> =
        TransactionGuard::from;

    const _: for<'a> fn(&'a TransactionGuard<'static>) -> Option<&'a Proc> =
        TransactionGuard::to_proc;

    const _: for<'a> fn(&'a TransactionGuard<'static>) -> Option<&'a Thread> =
        TransactionGuard::to_thread;

    const _: for<'a> fn(&'a TransactionGuard<'static>) -> &'a Transaction =
        <TransactionGuard<'static> as Deref>::deref;

    const _: fn(&Buffer) -> bool = Buffer::async_transaction;
    const _: fn(&Buffer) -> Option<&Node> = Buffer::target_node;
    const _: fn(&Node) -> u32 = Node::sched_policy;
    const _: fn(&Node) -> i32 = Node::min_priority;
    const _: fn(&Work) -> Option<&Pending> = Work::transaction;
    const _: fn(&TransactionData) -> bool = TransactionData::oneway;
    const _: fn(&TransactionData) -> u32 = TransactionData::code;
    const _: fn(&TransactionData) -> usize = TransactionData::size;
    const _: fn(&TransactionData) -> usize = TransactionData::buffer;
    const _: fn(&Alloc) -> usize = Alloc::free_async_space;
    const _: fn(&Alloc) -> i32 = Alloc::pid;

    const _: for<'a> fn(&'a ProcList) -> ProcListGuard<'a> = ProcList::lock;
    const _: for<'a> fn(&'a ProcListGuard<'static>) -> Procs<'a> = ProcListGuard::iter;
    const _: fn(&mut Procs<'static>) -> Option<&'static Proc> = <Procs<'static> as Iterator>::next;

    const _: for<'a> fn(&'a ProcGuard<'static>) -> &'a ProcLocked =
        <ProcGuard<'static> as Deref>::deref;

    const _: fn(&ProcLocked) -> i32 = ProcLocked::pid;
    const _: fn(&ProcLocked) -> Option<&Task> = ProcLocked::task;
    const _: fn(&ProcLocked, Priority) = ProcLocked::set_default_priority;
    const _: for<'a> fn(&'a ProcLocked) -> Threads<'a> = ProcLocked::threads;
    const _: for<'a> fn(&'a ProcLocked) -> Works<'a> = ProcLocked::todo;
    const _: fn(&ProcLocked) -> bool = ProcLocked::frozen;
    const _: fn(&ProcLocked) = ProcLocked::thaw;

    const _: for<'a> fn(&'a ProcLocked, &'a Thread) -> Option<&'a ThreadLocked> =
        ProcLocked::thread;

    const _: fn(&ThreadLocked) -> i32 = ThreadLocked::pid;
    const _: fn(&ThreadLocked) -> &Task = ThreadLocked::task;
    const _: fn(&ThreadLocked) -> Option<&Transaction> = ThreadLocked::stack;
    const _: for<'a> fn(&'a ThreadLocked) -> Works<'a> = ThreadLocked::todo;
    const _: fn(&ThreadLocked, &Thread) -> bool = <ThreadLocked as PartialEq<Thread>>::eq;
    const _: fn(&Thread, &ThreadLocked) -> bool = <Thread as PartialEq<ThreadLocked>>::eq;

    const _: fn(&mut Threads<'static>) -> Option<&'static ThreadLocked> =
        <Threads<'static> as Iterator>::next;

    const _: fn(&mut Works<'static>) -> Option<&'static Work> = <Works<'static> as Iterator>::next;

    /// Compiles only while `T` has no `Deref`: a locked view must not lend `lock()` through one,
    /// and `Fresh` must not reach the fields that 6.18 has not set yet.
    #[allow(
        dead_code,
        reason = "only the `const _` assertions use it, which rustc 1.82 does not count as a use"
    )]
    trait NoDeref<A> {
        fn check() {}
    }

    impl<T: ?Sized> NoDeref<()> for T {}

    impl<T: ?Sized + Deref> NoDeref<u8> for T {}

    const _: fn() = <ProcLocked as NoDeref<_>>::check;
    const _: fn() = <ThreadLocked as NoDeref<_>>::check;
    const _: fn() = <Fresh as NoDeref<_>>::check;

    /// What `Buffered::buffer` returns.
    #[allow(
        dead_code,
        reason = "only the `const _` assertions use it, which rustc 1.82 does not count as a use"
    )]
    struct NoBuffer;

    /// Compiles only while `Transaction` has no `buffer()` of its own: user space may free the
    /// buffer of a delivered transaction. See `Pending::buffer`.
    #[allow(
        dead_code,
        reason = "only the `const _` assertions use it, which rustc 1.82 does not count as a use"
    )]
    trait Buffered {
        fn buffer(&self) -> NoBuffer {
            NoBuffer
        }
    }

    impl Buffered for Transaction {}

    const _: fn(&Transaction) -> NoBuffer = <Transaction>::buffer;

    /// `android_vh_binder_trans(target_proc, proc, thread, tr)`: counts the synchronous calls that
    /// this thread makes while it serves a synchronous call itself.
    #[lunar::hook(android_vh_binder_trans)]
    fn binder_trans(
        calls: &super::Calls,
        _target: &Proc,
        proc: &Proc,
        thread: &Thread,
        tr: &TransactionData,
    ) {
        let nested = proc
            .lock()
            .thread(thread)
            .and_then(|thread| thread.stack())
            .is_some_and(|stack| stack.need_reply());
        if nested && !tr.oneway() {
            calls.0.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }

    // The other binder entries, so that each compiles on both branches. Their probes only read.

    #[lunar::hook(android_vh_binder_transaction_init)]
    fn binder_transaction_init(_: &(), t: &Fresh) {
        black_box((t.vendor_data(), t.as_ptr()));
    }

    #[lunar::hook(android_vh_binder_set_priority)]
    fn binder_set_priority(_: &(), t: &Pending, task: &Task) {
        let node = t.buffer().and_then(Buffer::target_node);
        black_box((node.map(Node::sched_policy), task.policy()));
    }

    #[lunar::hook(android_vh_binder_reply)]
    fn binder_reply(_: &(), target: &Proc, proc: &Proc, thread: &Thread, tr: &TransactionData) {
        black_box((target.pid(), proc.pid(), thread.pid(), tr.code()));
    }

    #[lunar::hook(android_vh_binder_wait_for_work)]
    fn binder_wait_for_work(_: &(), _proc_work: bool, thread: &Thread, proc: &ProcLocked) {
        let stack = proc.thread(thread).and_then(ThreadLocked::stack);
        black_box((stack.map(Transaction::flags), proc.frozen()));
    }

    #[lunar::hook(android_vh_binder_alloc_new_buf_locked)]
    fn binder_alloc_new_buf_locked(
        _: &(),
        size: usize,
        alloc: &Alloc,
        target: Option<&Proc>,
        _fail: &mut bool,
    ) {
        black_box((
            size,
            alloc.free_async_space(),
            alloc.pid(),
            target.map(Proc::pid),
        ));
    }

    #[lunar::hook(android_vh_binder_proc_transaction)]
    fn binder_proc_transaction(
        _: &(),
        _caller: &Task,
        _receiver: &Task,
        _thread: Option<&Task>,
        _node: i32,
        t: &Outgoing,
        _pending: bool,
    ) {
        black_box(t.parent().map(Transaction::vendor_data));
    }

    #[lunar::hook(android_vh_binder_proc_transaction_finish)]
    fn binder_proc_transaction_finish(
        _: &(),
        proc: &ProcLocked,
        t: &Outgoing,
        _thread: Option<&Task>,
        _pending: bool,
        _sync: bool,
    ) {
        let thread = proc.threads().next().map(ThreadLocked::as_ptr);
        black_box((proc.todo().count(), proc.as_ptr(), thread, t.oneway()));
    }

    #[lunar::hook(android_vh_binder_restore_priority)]
    fn binder_restore_priority(_: &(), t: Option<&Transaction>) {
        black_box(t.map(Transaction::from_tid));
    }

    #[lunar::hook(android_vh_free_oem_binder_struct)]
    fn free_oem_binder_struct(_: &(), t: &Transaction) {
        black_box((t.need_reply(), t.from_tid()));
    }

    #[lunar::hook(android_vh_binder_buffer_release)]
    fn binder_buffer_release(
        _: &(),
        proc: &Proc,
        thread: &Thread,
        buffer: &Buffer,
        detached: bool,
    ) {
        black_box((
            proc.pid(),
            thread.pid(),
            buffer.async_transaction(),
            detached,
        ));
    }

    /// The binder probes, unregistered in reverse order on drop.
    pub(super) struct Hooks {
        _release: Registration<binder_buffer_release::Hook>,
        _free: Registration<free_oem_binder_struct::Hook>,
        _restore: Registration<binder_restore_priority::Hook>,
        _finish: Registration<binder_proc_transaction_finish::Hook>,
        _entry: Registration<binder_proc_transaction::Hook>,
        _alloc: Registration<binder_alloc_new_buf_locked::Hook>,
        _wait: Registration<binder_wait_for_work::Hook>,
        _reply: Registration<binder_reply::Hook>,
        _priority: Registration<binder_set_priority::Hook>,
        _init: Registration<binder_transaction_init::Hook>,
        _trans: Registration<binder_trans::Hook>,
    }

    impl Hooks {
        pub(super) fn register(nested: &'static super::Calls) -> Result<Self> {
            let trans = binder_trans::register(nested)?;
            let init = binder_transaction_init::register(&())?;
            let priority = binder_set_priority::register(&())?;
            let reply = binder_reply::register(&())?;
            let wait = binder_wait_for_work::register(&())?;
            let alloc = binder_alloc_new_buf_locked::register(&())?;
            let entry = binder_proc_transaction::register(&())?;
            let finish = binder_proc_transaction_finish::register(&())?;
            let restore = binder_restore_priority::register(&())?;
            let free = free_oem_binder_struct::register(&())?;
            Ok(Self {
                _release: binder_buffer_release::register(&())?,
                _free: free,
                _restore: restore,
                _finish: finish,
                _entry: entry,
                _alloc: alloc,
                _wait: wait,
                _reply: reply,
                _priority: priority,
                _init: init,
                _trans: trans,
            })
        }
    }
}

lunar::module! {
    type: Api,
    name: "lunar_api",
    description: "Names every stable lunar interface item with its full type",
}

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
const _: fn(&Task) -> *mut lunar::bindings::task_struct = Task::as_ptr;
const _: fn() -> Current = current;
const _: for<'a> fn(&'a Current) -> &'a Task = Current::group_leader;
const _: for<'a> fn(&'a Current) -> &'a Task = <Current as core::ops::Deref>::deref;
const _: fn(&Task) -> Option<u32> = Task::running_cpu;
const _: fn(&Task) -> lunar::task::Comm = Task::comm;
const _: for<'a> fn(&'a Task, &'a rcu::Guard) -> Option<&'a Task> = Task::group_leader;
const _: fn(&Task, u32, i32) -> Result = Task::set_scheduler;
const _: fn(u32) -> bool = lunar::task::policy::realtime;

const _: [u32; 7] = {
    use lunar::task::policy::*;
    [NORMAL, FIFO, RR, BATCH, IDLE, DEADLINE, RESET_ON_FORK]
};

const _: for<'a> fn(&'a lunar::task::Comm) -> &'a [u8] =
    <lunar::task::Comm as core::ops::Deref>::deref;

const _: fn(&lunar::task::Comm, &mut core::fmt::Formatter<'_>) -> core::fmt::Result =
    <lunar::task::Comm as core::fmt::Display>::fmt;

const _: i32 = lunar::task::MAX_RT_PRIO;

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

// Cgroups.
const _: fn(&Subsys) -> bool = Subsys::is_cpu;

const _: for<'b> fn(&Css, &'b mut [u8]) -> Option<&'b [u8]> = Css::kernfs_path;
const _: fn() -> Option<&'static MemCgroup> = MemCgroup::root;
const _: fn(&MemCgroup) -> Option<MemCgroupRef> = MemCgroup::tryget_online;
const _: fn(&MemCgroup) -> u16 = MemCgroup::id;
const _: fn(&MemCgroup) -> bool = MemCgroup::is_dying;
const _: fn(&MemCgroup, PageState) -> usize = MemCgroup::page_state;

const _: [PageState; 5] = [
    PageState::ActiveAnon,
    PageState::InactiveAnon,
    PageState::ActiveFile,
    PageState::InactiveFile,
    PageState::FileRefault,
];

const _: fn(&lunar::cgroup::files::SeqFile, &[u8]) = lunar::cgroup::files::seq_write;

const _: for<'a> fn(&'a Charge) -> &'a MemCgroup = Charge::memcg;
const _: fn(&mut Charge, MemCgroupRef) = Charge::set;

// Cgroup files of the memory and cpu controllers, eventfd and the file LRU.
const _: fn(
    &'static lunar::cgroup::files::Table<lunar::cgroup::files::Memory, 1>,
) -> Result<lunar::cgroup::files::Registration> =
    lunar::cgroup::files::Table::<lunar::cgroup::files::Memory, 1>::register;

const _: fn(
    &'static lunar::cgroup::files::Table<lunar::cgroup::files::Cpu, 1>,
) -> Result<lunar::cgroup::files::Registration> =
    lunar::cgroup::files::Table::<lunar::cgroup::files::Cpu, 1>::register;

const _: fn(i32) -> Result<Eventfd> = Eventfd::get;
const _: fn(&Eventfd) = Eventfd::signal;
const _: fn(&EventfdSlot, Option<Eventfd>) -> Option<Eventfd> = EventfdSlot::replace;
const _: fn(&EventfdSlot) -> bool = EventfdSlot::signal;
const _: fn(&'static MemCgroup, &'static PgData) -> Lruvec<'static> = Lruvec::of;
const _: fn(&Lruvec<'static>) -> usize = Lruvec::file_pages;
const _: fn(&Lruvec<'static>) -> bool = Lruvec::is_lru_gen;
const _: fn(&Lruvec<'static>, usize) -> FileWalk<'static> = Lruvec::walk_file;
const _: fn(&mut FileWalk<'static>) -> Option<Isolated> = FileWalk::isolate;
const _: fn(&FileWalk<'static>) -> WalkStats = FileWalk::stats;
const _: for<'a> fn(&'a IsolatedFolio) -> Option<LockedFolio<'a>> = IsolatedFolio::try_lock;
const _: fn(&ChargeMover<'static>) -> &'static MemCgroup = ChargeMover::memcg;

lunar::branch! {
    android16_6_12 => {
        const _: fn(&ChargeMover<'static>, &LockedFolio<'static>) -> Result = ChargeMover::to_root;

        fn _move_charges(memcg: &MemCgroup) -> bool {
            memcg.move_charges(|mover| core::ptr::eq(mover.memcg(), memcg))
        }

        // The page cache view of smart cache style policies.
        use lunar::mm::File;
        use lunar::page_cache::{
            Batch,
            Inode,
            OemFlag,
            Walk, //
        };

        const _: usize = lunar::page_cache::BATCH;
        const _: fn() -> bool = lunar::page_cache::memcg_disabled;
        const _: fn(&Folio, OemFlag) -> bool = Folio::has_oem;
        const _: fn(&Folio, OemFlag) = Folio::set_oem;
        const _: fn(&Folio, OemFlag) = Folio::clear_oem;
        const _: fn(&Folio) -> usize = Folio::private;
        const _: fn(&Folio, &MemCgroup) -> bool = Folio::charged_to;
        const _: fn(&Folio) -> Option<IsolatedFolio> = Folio::isolate;
        const _: fn(&Inode) -> u32 = Inode::oem_bits;
        const _: fn(&Inode, u32, u32) = Inode::change_oem_bits;
        const _: for<'a> fn(&'a Inode) -> &'a AddressSpace = Inode::mapping;
        const _: for<'a> fn(&'a AddressSpace) -> Option<&'a Inode> = AddressSpace::host;
        const _: fn(&AddressSpace) -> bool = AddressSpace::is_empty;
        const _: for<'a> fn(&'a AddressSpace, core::ops::RangeInclusive<usize>) -> Walk<'a> =
            AddressSpace::walk;
        const _: fn(&mut Walk<'static>) -> Option<Batch> = <Walk<'static> as Iterator>::next;
        const _: fn(u32) -> Result<ARef<File>> = File::get;
        const _: for<'a> fn(&'a File) -> Option<&'a Inode> = File::cache_inode;

        fn _batch_pages(batch: &Batch) -> usize {
            batch.iter().map(Folio::nr_pages).sum()
        }

        // Bit spin locks with a lockdep class.
        use core::sync::atomic::{
            AtomicI32,
            AtomicI64,
            AtomicIsize, //
        };
        use lunar::sync::{
            atomic::AtomicAdd,
            BitLockClass,
            BitLockGuard, //
        };

        const _: fn(&'static CStr, u32) -> BitLockClass = BitLockClass::new;
        const _: fn(&'static BitLockClass) -> Result = BitLockClass::init;

        const _: for<'a> fn(&'static BitLockClass, &'a AtomicUsize) -> BitLockGuard<'a> =
            BitLockClass::lock;

        const _: fn(&BitLockGuard<'static>) -> &'static AtomicUsize = BitLockGuard::word;

        // Counter adds in the form of the C atomics.
        const _: fn(&AtomicI32, i32) = <AtomicI32 as AtomicAdd>::add;
        const _: fn(&AtomicI64, i64) = <AtomicI64 as AtomicAdd>::add;
        const _: fn(&AtomicIsize, isize) = <AtomicIsize as AtomicAdd>::add;
    }
    android17_6_18 => {
        // The rate limit of the _ratelimited log macros.
        const _: fn(&lunar::log::Ratelimit, &CStr) -> bool = lunar::log::Ratelimit::allow;
    }
}

// Folios, nodes and the vmscan enum of the mm hooks.
const _: fn(&Folio) -> usize = Folio::nr_pages;
const _: fn(&Folio) -> bool = Folio::is_hugetlb;
const _: Option<&BorrowedPage> = None;
const _: Option<&AddressSpace> = None;
const _: fn(&PgData) -> i32 = PgData::id;
const _: fn(&PgData) -> usize = PgData::file_pages;
const _: fn() -> lunar::mm::MemoryNodes = lunar::mm::memory_nodes;
const _: fn(&Lruvec<'static>, List) -> usize = Lruvec::pages;
const _: fn(&MemCgroup, usize, Reclaim) -> usize = MemCgroup::reclaim;

const _: Reclaim = Reclaim {
    swap: true,
    proactive: true,
    swappiness: Some(lunar::mm::MAX_SWAPPINESS),
};

const _: List = List::ActiveAnon;
const _: fn() -> bool = lunar::mm::lru_gen_enabled;
const _: fn() -> usize = lunar::mm::stat::mem_available;
const _: fn() -> usize = lunar::mm::stat::swap_total;
const _: fn(&ScanBalance) -> Scan = ScanBalance::get;
const _: fn(&mut ScanBalance, Scan) = ScanBalance::set;
const _: fn(&BlockDevice) -> u32 = BlockDevice::dev;

const _: for<'b> fn(&Css, &'b mut [u8]) -> &'b CStr = Css::name;
const _: fn(&Css) -> i32 = Css::id;

// CPUs.
const _: fn(u32, &fn()) -> Result = lunar::cpu::call_on;

const _: fn() -> IrqSaveGuard = IrqSaveGuard::new;

const _: for<'h> fn(&'h PerCpuVar<AtomicU64>, PossibleCpu) -> &'static AtomicU64 =
    PerCpuVar::<AtomicU64>::on;

const _: for<'h, 'a> fn(&'h PerCpuVar<AtomicU64>, &'a PreemptGuard) -> &'a AtomicU64 =
    PerCpuVar::<AtomicU64>::this;

const _: fn(&PerCpuVar<AtomicU64>, PerCpuOffset) -> *mut AtomicU64 = PerCpuVar::<AtomicU64>::slot;
const _: fn(&PreemptGuard) -> PossibleCpu = lunar::cpu::this;
const _: fn() = _pinned::<PreemptGuard>;
const _: fn() = _pinned::<lunar::sync::IrqPreemptGuard>;
const _: fn() = _pinned::<RawSpinGuard<'static, u32>>;
const _: fn() = _pinned::<RawSpinIrqOffGuard<'static, u32>>;
const _: fn() = _pinned::<RawSpinIrqGuard<'static, u32>>;
const _: fn() = _pinned::<lunar::c_owned::RawSpinGuard<'static>>;
const _: fn() = _pinned::<lunar::c_owned::RawSpinIrqOffGuard<'static>>;
const _: fn() = _pinned::<lunar::c_owned::RawSpinIrqGuard<'static>>;

// Raw spinlocks.
const _: fn(&'static CStr, u32) -> RawSpin<u32> = RawSpin::<u32>::new;

const _: fn(&RawSpin<u32>) -> RawSpinGuard<'_, u32> = RawSpin::<u32>::lock;
const _: fn(&RawSpin<u32>) -> Option<RawSpinGuard<'_, u32>> = RawSpin::<u32>::try_lock;
const _: fn(&RawSpin<u32>) -> RawSpinIrqOffGuard<'_, u32> = RawSpin::<u32>::lock_irq;
const _: fn(&RawSpin<u32>) -> RawSpinIrqGuard<'_, u32> = RawSpin::<u32>::lock_irqsave;
const _: fn(&RawSpinLock) -> lunar::c_owned::RawSpinGuard<'_> = RawSpinLock::lock;
const _: fn(&RawSpinLock) -> Option<lunar::c_owned::RawSpinGuard<'_>> = RawSpinLock::try_lock;
const _: fn(&RawSpinLock) -> lunar::c_owned::RawSpinIrqOffGuard<'_> = RawSpinLock::lock_irq;

// Static keys.
const _: fn(&StaticKey) -> bool = StaticKey::enabled;

const _: fn(&StaticKey) = StaticKey::enable;
const _: fn(&StaticKey) = StaticKey::disable;

const _: fn(fn() -> AtomicU64) -> Result<lunar::cpu::PerCpuBox<AtomicU64>> =
    lunar::cpu::PerCpuBox::<AtomicU64>::new;

const _: fn(&lunar::cpu::PerCpuBox<AtomicU64>, lunar::cpu::PossibleCpu) -> &AtomicU64 =
    lunar::cpu::PerCpuBox::on;

const _: for<'a> fn(&'a lunar::cpu::PerCpuBox<AtomicU64>, &'a PreemptGuard) -> &'a AtomicU64 =
    lunar::cpu::PerCpuBox::this;

const _: fn(&lunar::cpu::PerCpuBox<AtomicU64>) -> &AtomicU64 = lunar::cpu::PerCpuBox::raw_cpu;

const _: fn(&lunar::cpu::PerCpuBox<AtomicU64>) -> u64 = |slots| {
    slots
        .iter()
        .map(|slot| slot.load(core::sync::atomic::Ordering::Relaxed))
        .sum()
};

// Parsers.
const _: fn(&CStr) -> &CStr = lunar::parse::skip_spaces;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
const _: fn(&OnlineCpus, &fn()) -> Result = OnlineCpus::on_each;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
const _: fn(&OnlineCpus) -> bool = OnlineCpus::all_present;

// The CPU stopper and CPU hotplug states.
const _: fn(Option<&lunar::cpumask::Cpumask>, &fn() -> Result) -> Result = lunar::cpu::stop_machine;

const _: fn(u32, &fn() -> Result) -> Result = lunar::cpu::stop_one;
const _: fn(u32, &'static lunar::cpu::StopWork, fn()) -> Result = lunar::cpu::stop_one_nowait;
const _: fn() -> lunar::cpu::StopWork = lunar::cpu::StopWork::new;
const _: fn(&lunar::cpu::StopWork) -> bool = lunar::cpu::StopWork::is_pending;
const _: fn(&lunar::cpu::StopWork) -> Result = lunar::cpu::StopWork::flush;

const _: fn(&'static lunar::cpuhp::State) -> Result<lunar::cpuhp::Registration> =
    lunar::cpuhp::State::register;

// The RCU write side.
const _: fn() -> rcu::Ptr<u32> = rcu::Ptr::null;

const _: for<'g> fn(&rcu::Ptr<u32>, &'g rcu::Guard) -> Option<&'g u32> = rcu::Ptr::read;
const _: for<'g> fn(&rcu::Ptr<u32>, &'g PreemptGuard) -> Option<&'g u32> = rcu::Ptr::read_sched;

const _: for<'g> fn(&rcu::Ptr<u32>, &'g RawSpinGuard<'static, u32>) -> Option<&'g u32> =
    rcu::Ptr::read_sched;

const _: fn(&rcu::Ptr<u32>, &'static u32) = rcu::Ptr::publish;
const _: fn(&rcu::Ptr<u32>) = rcu::Ptr::clear;
const _: fn(&rcu::Ptr<u32>) -> bool = rcu::Ptr::is_null;
const _: fn() = rcu::synchronize;
const _: fn() = rcu::barrier;

// Atomic notifier chains.
const _: fn(&AtomicHead<u32>, c_ulong, &mut u32) -> Result = AtomicHead::<u32>::call;

const _: fn(&AtomicHead<u32>) -> bool = AtomicHead::<u32>::is_empty;

const _: fn(&'static AtomicHead<u32>, ChainLog) -> Result<AtomicNotifier<ChainLog, u32>> =
    AtomicHead::<u32>::register;

// CPUFreq policies.
#[cfg(CONFIG_CPU_FREQ)]
const _: fn(&lunar::cpufreq::PolicyRef) -> u32 = lunar::cpufreq::PolicyRef::cur_freq;

#[cfg(CONFIG_CPU_FREQ)]
const _: fn(&lunar::cpufreq::Policy<'static>) -> u32 = lunar::cpufreq::Policy::cpu;

#[cfg(CONFIG_CPU_FREQ)]
const _: fn(&lunar::cpufreq::Policy<'static>, &lunar::cpufreq::PolicyRef) -> bool =
    lunar::cpufreq::Policy::same_as;

#[cfg(CONFIG_CPU_FREQ)]
const _: fn(PolicyLog) -> Result<lunar::cpufreq::PolicyNotifier<PolicyLog>> =
    lunar::cpufreq::PolicyNotifier::new;

// CPU masks.
const _: fn() -> &'static Cpumask = lunar::cpumask::online;

const _: fn() -> &'static Cpumask = lunar::cpumask::possible;
const _: fn() -> &'static Cpumask = lunar::cpumask::present;
const _: fn() -> &'static Cpumask = lunar::cpumask::active;

const _: fn(&Cpumask) -> Option<CpuId> = Cpumask::first;

const _: fn(&Cpumask) -> Option<CpuId> = Cpumask::last;

const _: fn(&Cpumask, CpuId) -> Option<CpuId> = Cpumask::next;

const _: fn(&Cpumask, CpuId) -> Option<CpuId> = Cpumask::next_wrap;

const _: for<'a> fn(&'a Cpumask) -> lunar::cpumask::Iter<'a> = Cpumask::iter;

const _: fn(&mut Cpumask, &Cpumask, &Cpumask) -> bool = Cpumask::and;

const _: fn(&mut Cpumask, &Cpumask, &Cpumask) = Cpumask::or;

const _: fn(&mut Cpumask, &Cpumask) -> bool = Cpumask::andnot_with;

const _: fn(&Cpumask, &Cpumask) -> bool = Cpumask::subset;

const _: fn() -> Static = Static::new;
const _: fn(&Static, CpuId) = Static::set;
const _: fn(&Static, CpuId) = Static::clear;

// Input handlers.
#[cfg(CONFIG_INPUT)]
const _: fn(&'static lunar::input::Handler) -> Result<lunar::input::Registration> =
    lunar::input::Handler::register;

// Modules, logs, memory, proc and sysfs.
const _: fn(&'static ThisModule) = lunar::module::pin;

const _: fn(&CStr) -> ! = lunar::log::panic;
const _: fn() -> usize = lunar::mm::stat::totalram_pages;
const _: lunar::procfs::ReadMode = lunar::procfs::ReadMode::Snapshot;
const _: lunar::sysfs::Parent<'static> = lunar::sysfs::Parent::Fs;

#[cfg(CONFIG_LUNAR_CORE_STATS)]
const _: fn(&lunar_core::stats::Dir) -> Result<lunar::sysfs::KObj> = lunar_core::stats::Dir::kobj;

// Array parameters and trace_printk.
const _: fn(&lunar::module_param::ParamArray<u32, 4>, usize) -> u32 =
    lunar::module_param::ParamArray::<u32, 4>::get;

const _: fn(&lunar::module_param::ParamArray<u32, 4>, usize, u32) =
    lunar::module_param::ParamArray::<u32, 4>::set;

const _: fn(&lunar::module_param::ParamArray<bool, 2>) -> [bool; 2] =
    lunar::module_param::ParamArray::<bool, 2>::values;

// Block and UFS trace views, task accounting, wall-clock seconds and misc device files.
const _: fn(lunar::block::Bio<'static>) -> Option<lunar::block::DataOp> =
    lunar::block::Bio::data_op;

const _: fn(lunar::block::Bio<'static>) -> Option<u32> = lunar::block::Bio::dev;
const _: fn(lunar::block::Bio<'static>) -> u32 = lunar::block::Bio::size;
const _: fn(lunar::block::Request<'static>) -> u32 = lunar::block::Request::bytes;
const _: fn(lunar::block::Request<'static>) -> u64 = lunar::block::Request::start_ns;

const _: fn(lunar::block::ufs::Lrb<'static>) -> Option<lunar::block::ufs::Command> =
    lunar::block::ufs::Lrb::command;

#[cfg(all(CONFIG_TASK_XACCT, CONFIG_TASK_IO_ACCOUNTING))]
const _: fn(&Task, &lunar::sync::rcu::Guard) -> lunar::task::Io = Task::io;

const _: for<'g> fn(&'g Task, &'g lunar::sync::rcu::Guard) -> Option<&'g Task> = Task::real_parent;

const _: fn(&Task) -> u64 = Task::start_boottime;
const _: fn(&Task) -> u8 = Task::state_char;
const _: fn() -> i64 = lunar::time::real_seconds;
const _: fn(&lunar::miscdevice::Fasync) = lunar::miscdevice::Fasync::notify_input;

const _: fn(&mut lunar::miscdevice::ReadBuf<'static>, &mut i64, &[u8]) -> Result<usize> =
    lunar::miscdevice::ReadBuf::copy;

// Device tree.
const _: fn(&Node, &CStr) -> bool = Node::property_present;

const _: fn(&Node, &CStr) -> bool = Node::is_compatible;
const _: fn(RebootLog) -> Result<RebootNotifier<RebootLog>> = RebootNotifier::new;

const _: fn(c_ulong) -> RebootEvent = RebootEvent::Other;

// Proc files.

/// The whole contents of `/proc/lunar_api/snapshot`. `READ_MAX` is its exact length, so the file
/// has no NUL padding and `stat` reports this length.
const SNAPSHOT: &[u8] = b"lunar_api snapshot 0123456789\n";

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

const _: fn() = _plain::<u64>;

// Strings.
const _: fn(core::fmt::Arguments<'_>) -> Result<lunar::str::CString> =
    lunar::str::CString::try_from_fmt;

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

const _: fn() = lunar::sync::barrier::smp_mb;
const _: fn() = lunar::sync::barrier::smp_wmb;
const _: fn() = lunar::sync::barrier::smp_rmb;

const _: fn(u32) -> StaticSpin<u32> = StaticSpin::<u32>::new_plain;
const _: fn(u32) -> StaticSpin<u32> = StaticSpin::<u32>::new;
const _: fn(u32) -> StaticSpin<u32, true> = StaticSpin::<u32, true>::new;
const _: fn(&'static StaticSpin<u32>, &'static CStr) -> Result = StaticSpin::<u32>::init;

// Static wait queues, kernel threads and static delayed work.
const _: fn() -> StaticWaitQueue = StaticWaitQueue::new;
const _: fn(&'static StaticWaitQueue, &'static CStr) -> Result = StaticWaitQueue::init;
const _: fn(&'static StaticWaitQueue) -> bool = StaticWaitQueue::is_active;
const _: fn(&'static StaticWaitQueue) = StaticWaitQueue::wake_up;
const _: for<'a> fn(&'a KThread<Sleeper>) -> &'a Task = KThread::<Sleeper>::task;
const _: fn(&Context) -> bool = Context::try_to_freeze;
const _: fn(&Context, Jiffies) -> Jiffies = Context::sleep;
const _: fn(Jiffies) -> Msecs = lunar::time::jiffies_to_msecs;
const _: fn(Sleeper) -> StaticDelayedWork<Sleeper> = StaticDelayedWork::<Sleeper>::new;

const _: fn(StaticDelayedWork<Sleeper>) -> StaticDelayedWork<Sleeper> =
    StaticDelayedWork::<Sleeper>::deferrable;

const _: fn(StaticDelayedWork<Sleeper>) -> StaticDelayedWork<Sleeper> =
    StaticDelayedWork::<Sleeper>::power_efficient;

const _: fn(&'static StaticDelayedWork<Sleeper>) -> Result = StaticDelayedWork::<Sleeper>::init;

const _: fn(&'static StaticDelayedWork<Sleeper>, Jiffies) -> bool =
    StaticDelayedWork::<Sleeper>::schedule;

const _: fn(&'static StaticDelayedWork<Sleeper>) -> bool = StaticDelayedWork::<Sleeper>::cancel;

const _: fn(&'static StaticDelayedWork<Sleeper>) -> bool =
    StaticDelayedWork::<Sleeper>::cancel_sync;

const _: SystemQueue = SystemQueue::PowerEfficient;

const _: _Local = _Local {
    _not_send: NotThreadSafe,
};

#[cfg(CONFIG_CPU_FREQ)]
struct PolicyLog;

#[cfg(CONFIG_CPU_FREQ)]
impl lunar::cpufreq::PolicyObserver for PolicyLog {
    fn create(&self, policy: &lunar::cpufreq::Policy<'_>) {
        pr_info!("policy {} created\n", policy.cpu());
    }
}

// Atomic notifier chains.
#[expect(
    dead_code,
    reason = "only names the observer type of AtomicHead::register"
)]
struct ChainLog;

impl AtomicObserver<u32> for ChainLog {
    fn notify(&self, val: c_ulong, _data: &mut u32) -> Result {
        pr_info!("chain event {}\n", val);
        Ok(())
    }
}

// Reboot notifiers.
struct RebootLog;

impl RebootObserver for RebootLog {
    fn reboot(&self, event: RebootEvent) {
        pr_info!("reboot event {:?}\n", event);
    }
}

// Vendor hooks, attached for as long as the module is loaded.
struct Calls(AtomicU64);

/// The cpu cgroup that the attach hook last saw the writing task enter, as `kernfs_path` gives
/// it. The hook runs under `cgroup_mutex`, so two records never overlap.
struct Attach {
    len: AtomicUsize,
    path: [AtomicU8; 64],
}

impl Attach {
    fn record(&self, path: &[u8]) {
        for (cell, byte) in self.path.iter().zip(path) {
            cell.store(*byte, Ordering::Relaxed);
        }
        self.len
            .store(path.len().min(self.path.len()), Ordering::Release);
    }
}

struct SnapshotFile;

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

/// A guard that must stay on the CPU or the task that created it.
struct _Local {
    _not_send: NotThreadSafe,
}

/// Sleeps on [`WAIT`] until the flag is set or the thread is told to stop.
#[allow(
    dead_code,
    reason = "used only by `REFRESH` and the `const _` assertions, which rustc 1.82 ignores"
)]
struct Sleeper;

impl ThreadFn for Sleeper {
    fn run(&self, ctx: &Context) -> i32 {
        ctx.set_freezable();
        WAIT.wait_freezable(|| ctx.should_stop());
        0
    }
}

impl DelayedWorkFn for Sleeper {
    fn run(&self, context: &WorkContext<'_>) {
        context.schedule(0);
    }
}

// One word of task_struct.android_oem_data1, claimed in manifest.toml.
lunar::oem_slot! {
    static SLOT = task_struct.android_oem_data1[0];
}

static CALLS: Calls = Calls(AtomicU64::new(0));

/// Synchronous Binder calls made while serving one (see `binder::binder_trans`).
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
static NESTED: Calls = Calls(AtomicU64::new(0));

static ATTACH: Attach = Attach {
    len: AtomicUsize::new(0),
    path: [const { AtomicU8::new(0) }; 64],
};

static SNAPSHOT_FILE: SnapshotFile = SnapshotFile;

static HOOK_FILE: HookFile = HookFile;

/// A plain global spinlock (`spin_lock()`), taken once at load time.
static PLAIN: StaticSpin<u32> = StaticSpin::new_plain(0);

lunar::static_key! {
    API_KEY {
        default: false,
    },
}

/// Counts the events that the input handler saw.
#[cfg(CONFIG_INPUT)]
static INPUT_EVENTS: AtomicUsize = AtomicUsize::new(0);

#[allow(
    dead_code,
    reason = "used only by `Sleeper::run`, which only the `const _` assertions reach"
)]
static WAIT: StaticWaitQueue = StaticWaitQueue::new();

#[allow(
    dead_code,
    reason = "used only by `_refresh()`, which keeps these calls compiled"
)]
static REFRESH: StaticDelayedWork<Sleeper> = StaticDelayedWork::new(Sleeper)
    .deferrable()
    .power_efficient();

fn _trace_printk(value: u64) {
    lunar::trace_printk!("lunar_api {} \n", value);
}

fn _refresh() -> bool {
    REFRESH.schedule(1) && REFRESH.cancel_sync()
}

fn _processes(rcu: &rcu::Guard) -> impl Iterator<Item = &Task> {
    lunar::task::processes(rcu)
}

fn _threads<'g>(task: &'g Task, rcu: &'g rcu::Guard) -> impl Iterator<Item = &'g Task> {
    task.threads(rcu)
}

fn _tasks(taskset: &Taskset) -> impl Iterator<Item = (&Task, &Css)> {
    taskset.tasks()
}

fn _memcg_addr(memcg: &MemCgroup) -> bool {
    !memcg.as_ptr().is_null()
}

fn _nodes() -> impl Iterator<Item = Node> {
    Node::all()
}

/// `android_vh_cgroup_attach(struct cgroup_subsys *ss, struct cgroup_taskset *tset)`.
#[lunar::hook(android_vh_cgroup_attach)]
fn cgroup_attach(data: &Attach, ss: &Subsys, tset: &Taskset) {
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

/// `android_vh_is_fpsimd_save(struct task_struct *prev, struct task_struct *next)`.
#[lunar::hook(android_vh_is_fpsimd_save)]
fn is_fpsimd_save(data: &Calls, prev: &Task, _next: &Task) {
    if prev.is_current() {
        data.0.fetch_add(1, Ordering::Relaxed);
    }
}

// Plain data that can cross the user-space boundary.
fn _plain<T: lunar::transmute::AsBytes + lunar::transmute::FromBytes>() {}

fn _pinned<T: lunar::cpu::Pinned>() {}

fn _static_key() -> (bool, bool, &'static StaticKey) {
    (API_KEY.likely(), API_KEY.unlikely(), &API_KEY)
}

fn _cstring(name: &lunar::str::CString) -> &CStr {
    name
}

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
    PLAIN.init(c"lunar_api_plain")?;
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
/// `LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT`; each call refuses with IRQs disabled.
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
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
    check_each_cpu()?;
    Ok(())
}

/// Runs a function on every online CPU under the hotplug read lock: it must run once on each CPU
/// of the online mask copied in the same section and nowhere else. `all_present` must agree with
/// that mask, as every possible CPU of the QEMU guest is present. Then checks the refusal.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
fn check_each_cpu() -> Result {
    use lunar::cpumask::StackCpumask;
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
        .filter(|node| node.property_present(c"compatible"))
        .filter(|node| node.is_compatible(c"arm,psci-1.0"))
        .count();
    if psci != 1 || nodes.next().is_some() {
        return Err(EINVAL);
    }
    Ok(())
}

/// The mask of a single CPU.
fn only(cpu: CpuId) -> lunar::cpumask::StackCpumask {
    let mut mask = lunar::cpumask::StackCpumask::new_zero();
    mask.set(cpu);
    mask
}

/// Computes masks with the cpumask operations and checks each result against what the inputs
/// imply: CPU 0 is online and active, online CPUs are present and present CPUs possible, and
/// the walk of the possible mask agrees with its weight, first and last CPU.
fn check_cpumask() -> Result {
    use lunar::cpumask::{
        self,
        StackCpumask, //
    };
    let cpu0 = CpuId::from_u32(0).ok_or(EINVAL)?;
    let (online, possible) = (cpumask::online(), cpumask::possible());
    if !online.test(cpu0)
        || !cpumask::active().test(cpu0)
        || !online.subset(cpumask::present())
        || !cpumask::present().subset(possible)
        || !online.intersects(possible)
    {
        return Err(EINVAL);
    }
    let last = possible.last().ok_or(EINVAL)?;
    if possible.iter().count() as u32 != possible.weight()
        || possible.first() != Some(cpu0)
        || possible.iter().last() != Some(last)
        || possible.next(last).is_some()
        || possible.next_wrap(last) != Some(cpu0)
    {
        return Err(EINVAL);
    }
    let mut mask = StackCpumask::new_zero();
    mask.or(online, possible);
    let full = mask.equal(possible);
    let some = mask.andnot(possible, online);
    let none = !mask.and(&only(cpu0), cpumask::active());
    if !full || some == online.equal(possible) || none || mask.weight() != 1 {
        return Err(EINVAL);
    }
    mask.xor_with(&only(cpu0));
    mask.or_with(&only(last));
    if mask.first() != Some(last) || !mask.and_with(possible) || mask.andnot_with(&only(last)) {
        return Err(EINVAL);
    }
    mask.xor(possible, online);
    mask.clear_all();
    if !mask.empty() || mask.first().is_some() {
        return Err(EINVAL);
    }
    static PICKED: cpumask::Static = cpumask::Static::new();
    PICKED.set(last);
    let picked = PICKED.test(last) && PICKED.weight() == 1 && PICKED.subset(possible);
    PICKED.clear(last);
    if !picked || !PICKED.empty() {
        return Err(EINVAL);
    }
    Ok(())
}

/// The event function of `INPUT`: counts, as an event function must not sleep.
#[cfg(CONFIG_INPUT)]
fn on_input(_ty: u32, _code: u32, _value: i32) {
    INPUT_EVENTS.fetch_add(1, Ordering::Relaxed);
}

/// Registers the input handler, which connects the key devices of the guest (the power key of
/// QEMU's virt machine), checks that a second registration is refused, and unregisters it.
#[cfg(CONFIG_INPUT)]
fn check_input() -> Result {
    let registration = INPUT.register()?;
    if INPUT.register().is_ok() {
        return Err(EINVAL);
    }
    drop(registration);
    drop(INPUT.register()?);
    Ok(())
}

lunar::proc! {
    PROC_NODES {
        dir: lunar_api,
        snapshot {
            file: SnapshotFile,
            data: &SNAPSHOT_FILE,
            perm: read_only,
        },
        hooks {
            file: HookFile,
            data: &HOOK_FILE,
            perm: read_only,
        },
    },
}

#[cfg(CONFIG_INPUT)]
lunar::input_handler! {
    INPUT {
        name: c"lunar_api",
        handle: c"lunar_api_keys",
        event: on_input,
        keys {
            evbit: [EV_KEY],
        },
    },
}

struct Api {
    _proc: Dir,
    _attach: Registration<cgroup_attach::Hook>,
    _fpsimd: Registration<is_fpsimd_save::Hook>,
    #[cfg(CONFIG_ANDROID_BINDER_IPC)]
    _binder: binder::Hooks,
    _reboot: RebootNotifier<RebootLog>,
    #[cfg(CONFIG_CPU_FREQ)]
    _policies: lunar::cpufreq::PolicyNotifier<PolicyLog>,
}

impl Module for Api {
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
        check_cpumask()?;
        #[cfg(CONFIG_INPUT)]
        check_input()?;
        let _ = lunar::task::capable(Capability::SYS_BOOT);
        if lunar::mm::stat::totalram_pages() == 0 {
            return Err(EINVAL);
        }
        drop(lunar::sysfs::KObj::from_parent(lunar::sysfs::Parent::Fs)?);
        let proc = PROC_NODES.register()?;
        let state = Self {
            _proc: proc,
            _attach: cgroup_attach::register(&ATTACH)?,
            _fpsimd: is_fpsimd_save::register(&CALLS)?,
            #[cfg(CONFIG_ANDROID_BINDER_IPC)]
            _binder: binder::Hooks::register(&NESTED)?,
            _reboot: RebootNotifier::new(RebootLog)?,
            #[cfg(CONFIG_CPU_FREQ)]
            _policies: lunar::cpufreq::PolicyNotifier::new(PolicyLog)?,
        };
        // Last, after every step that can fail: from here on rmmod fails with EWOULDBLOCK.
        lunar::module::pin(module);
        pr_info!("ok\n");
        Ok(state)
    }
}

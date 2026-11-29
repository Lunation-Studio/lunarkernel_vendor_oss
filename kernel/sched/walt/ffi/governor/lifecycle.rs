// SPDX-License-Identifier: GPL-2.0-only

//! CPUFreq lifecycle trampolines and ownership of pinned WALT state.

use super::*;
use lunar::cpufreq::governor::{
    sysfs::Set,
    Callbacks,
    Registration, //
};
use lunar::kthread::worker::Thread;

static WALT: Registration = Registration::new(
    c"walt",
    0,
    Callbacks {
        init: init,
        exit: exit,
        start: start,
        stop: stop,
        limits: limits,
    },
);

static mut WORKER_KEY: MaybeUninit<bindings::lock_class_key> = MaybeUninit::zeroed();

pub(crate) struct Attached<'a>(State<'a>);

pub(crate) struct Update<'a>(State<'a>, Cpu);

pub(crate) struct Owned<'a>(State<'a>);

struct UpdateGuard(*mut bindings::raw_spinlock_t, PhantomData<*mut ()>);

impl Drop for UpdateGuard {
    #[inline(always)]
    fn drop(&mut self) {
        // SAFETY: This is the matching unlock on the same CPU as acquisition.
        unsafe { bindings::_raw_spin_unlock(self.0) };
    }
}

struct WorkGuard(*mut bindings::mutex, PhantomData<*mut ()>);

impl Drop for WorkGuard {
    fn drop(&mut self) {
        // SAFETY: The guard holds this initialized worker mutex on the current task.
        unsafe { bindings::mutex_unlock(self.0) };
    }
}

impl State<'_> {
    #[inline(always)]
    fn work_mutex(self) -> *mut bindings::mutex {
        // SAFETY: The initialized slow-path mutex is embedded at a stable address.
        unsafe { addr_of_mut!((*self.0.as_ptr()).work_lock) }
    }

    fn link(self) -> *mut bindings::list_head {
        // SAFETY: The policy's embedded sysfs node is pinned for the life of the policy.
        unsafe { addr_of_mut!((*self.0.as_ptr()).tunables_hook) }
    }

    pub(crate) fn with_work_mutex<R>(self, call: impl FnOnce() -> R) -> R {
        let lock = self.work_mutex();
        // SAFETY: Slow-path process-context callers follow the original mutex/update-lock order.
        unsafe { bindings::mutex_lock(lock) };
        let _guard = WorkGuard(lock, PhantomData);
        call()
    }

    pub(crate) fn count_reasons_if_enabled(self) {
        #[cfg(CONFIG_SCHED_WALT_STATS)]
        self.count_reasons();
    }
}

impl<'a> Update<'a> {
    #[inline(always)]
    pub(crate) fn state(&self) -> State<'a> {
        self.0
    }

    #[inline(always)]
    pub(crate) fn cpu(&self) -> Cpu {
        self.1
    }

    #[inline(always)]
    pub(crate) fn with_lock<R>(&self, run: impl FnOnce() -> R) -> R {
        let lock = self.0.update_lock();
        // SAFETY: The update callback holds the rq lock and uses the original raw lock order.
        unsafe { bindings::_raw_spin_lock(lock) };
        let _guard = UpdateGuard(lock, PhantomData);
        run()
    }
}

impl<'a> Attached<'a> {
    pub(crate) fn state(&self) -> State<'a> {
        self.0
    }

    pub(crate) fn reset_cpu(&self, cpu: PossibleCpu) {
        let slot = cpu_slot(cpu);
        // SAFETY: The CPUFreq core drained this slot's old callback. CPU storage may be
        // reset before new hooks are installed. Publish the policy pointer atomically for
        // the independent adaptive-frequency API.
        unsafe {
            const POLICY: usize = offset_of!(raw::waltgov_cpu, wg_policy);
            const TAIL: usize = POLICY + size_of::<*mut raw::waltgov_policy>();
            let bytes = slot.0.as_ptr().cast::<u8>();
            bytes.write_bytes(0, POLICY);
            bytes
                .add(TAIL)
                .write_bytes(0, size_of::<raw::waltgov_cpu>() - TAIL);
        }
        slot.set_id(cpu.id());
        slot.policy_slot()
            .store(self.0 .0.as_ptr(), Ordering::Release);
    }

    pub(crate) fn install(&self, cpu: PossibleCpu) {
        // SAFETY: The CPU's embedded callback is live and start completed its initialization.
        unsafe { raw::walt_gov_install(cpu.id() as i32, cpu_slot(cpu).0.as_ptr().cast()) };
    }

    pub(crate) fn remove(&self, cpu: PossibleCpu) {
        // SAFETY: This lifecycle callback owns the CPUFreq update hook for this CPU.
        unsafe { raw::walt_gov_remove(cpu.id() as i32) };
    }

    pub(crate) fn drain(&self) {
        // SAFETY: Stop is in process context with IRQs enabled. Removing the hooks and
        // waiting for RCU quiesces all submitters. The C wrapper queues on the current CPU
        // or an online fallback, so callbacks for a shared policy can overlap. BUSY can
        // clear early only after a later invocation has entered its IRQ-disabled section
        // and cleared PENDING. The second grace period waits for those sections to exit
        // before the final worker cancel. The policy stays pinned throughout.
        unsafe {
            bindings::synchronize_rcu();
            if !self.0.policy().fast_switch_enabled() {
                IrqWork::from_raw(self.0.irq()).sync();
                bindings::synchronize_rcu();
                Work::from_raw(self.0.work()).cancel_sync();
            }
        }
    }

    pub(crate) fn detach(self) {
        let state = self.0;
        let policy = state.policy();
        let tunables = state.tunables();
        for cpu in mask_cpus(policy.related_cpus()) {
            let _ = cpu_slot(cpu).policy_slot().compare_exchange(
                state.0.as_ptr(),
                ptr::null_mut(),
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        // SAFETY: Stop has drained the scheduler updates. Clear the other RCU publication
        // before releasing tunables. The final sysfs detach drains callbacks before freeing.
        unsafe {
            bindings::synchronize_rcu();
            tunables.attr_set().detach(state.link(), || {
                policy.set_data(ptr::null_mut());
                save_cache(policy, tunables);
            });
        }
        drop(Owned(state));
        policy.disable_fast_switch();
    }
}

impl<'a> Owned<'a> {
    pub(crate) fn new(policy: Policy<'a>) -> Result<Self> {
        // SAFETY: The C state admits a zero initialization before its locks are initialized.
        let empty = unsafe { MaybeUninit::<raw::waltgov_policy>::zeroed().assume_init() };
        let mut allocation = KBox::new(empty, GFP_KERNEL)?;
        allocation.policy = policy.as_raw();
        // SAFETY: KBox::into_raw returns its allocation's non-null address. It will not move.
        let address = unsafe { NonNull::new_unchecked(KBox::into_raw(allocation)) };
        let state = State(address, PhantomData);
        // SAFETY: We exclusively own the new state and its update lock has not been published.
        unsafe { raw::walt_gov_init_locks(state.update_lock(), ptr::null_mut(), ptr::null_mut()) };
        Ok(Self(state))
    }

    pub(crate) fn init_worker(&self) -> Result {
        let state = self.0;
        let policy = state.policy();
        if policy.fast_switch_enabled() {
            return Ok(());
        }
        let cpu = policy.related_cpus().iter().next().ok_or(EINVAL)?;
        // SAFETY: All objects are private, pinned and drained before freeing the policy.
        let thread = unsafe {
            Work::init(state.work(), run_work);
            Worker::init(
                state.worker(),
                c"(&wg_policy->worker)->lock",
                addr_of_mut!(WORKER_KEY).cast(),
            );
            Worker::from_raw(state.worker()).create_thread(c"waltgov:%d", cpu as i32)
        };
        let thread = match thread {
            Ok(thread) => thread,
            Err(error) => {
                // SAFETY: This logger only reads a scalar errno in process context.
                unsafe { raw::walt_gov_thread_error(error.to_errno() as lunar::ffi::c_long) };
                return Err(error);
            }
        };
        if let Err(error) = thread.set_fifo(50) {
            drop(thread);
            // SAFETY: The logger has no mutable arguments and is safe in process context.
            unsafe { raw::walt_gov_priority_error() };
            return Err(error);
        }
        // SAFETY: The worker is stopped and has not been published. The related mask is held
        // stable by CPUFreq, and IRQ work and the mutex are initialized before waking it.
        // The IRQ callback only submits kthread work via a raw spinlock and can run in
        // hard IRQ context. On RT, use hard work so the teardown grace period covers it.
        unsafe {
            thread.bind(policy.related_mask());
            #[cfg(CONFIG_PREEMPT_RT)]
            IrqWork::init_hard(state.irq(), run_irq);
            #[cfg(not(CONFIG_PREEMPT_RT))]
            IrqWork::init(state.irq(), run_irq);
            raw::walt_gov_init_locks(ptr::null_mut(), ptr::null_mut(), state.work_mutex());
        }
        thread.wake();
        // SAFETY: The worker cannot queue until start; this owner will stop the thread once.
        unsafe { addr_of_mut!((*state.0.as_ptr()).thread).write(thread.into_raw()) };
        Ok(())
    }

    pub(crate) fn publish(self) -> Result {
        let state = self.0;
        let policy = state.policy();
        // SAFETY: C tunables admit all zeroes before the locks and list are initialized.
        let raw = unsafe { MaybeUninit::zeroed().assume_init() };
        let allocation = KBox::new(
            TunableStorage {
                raw,
                policy: state.0,
                targets: UnsafeCell::new(None),
            },
            GFP_KERNEL,
        )?;
        // SAFETY: KBox returns the pinned allocation; TunableStorage starts with the C layout.
        let address = unsafe { NonNull::new_unchecked(KBox::into_raw(allocation).cast()) };
        let tunables = Tunables(address, PhantomData);
        // SAFETY: Only init owns these fields. The core owns the tunables after add and the
        // release callback consumes the KBox, even when the kobject could not be added.
        unsafe {
            tunables.attr_set().init(state.link());
            raw::walt_gov_init_locks(ptr::null_mut(), tunables.target_lock(), ptr::null_mut());
            addr_of_mut!((*tunables.0.as_ptr()).target_loads)
                .write(addr_of!(DEFAULT_TARGET).cast_mut());
            addr_of_mut!((*tunables.0.as_ptr()).ntarget_loads).write(1);
            addr_of_mut!((*state.0.as_ptr()).tunables).write(tunables.0.as_ptr());
            policy.set_data(state.0.as_ptr().cast());
        }
        governor::tunables::defaults(state);
        if let Some(cached) = cached_tunables(policy.cpu()) {
            governor::tunables::copy(cached, tunables);
            governor::tunables::inflate(state);
        }
        // SAFETY: The set is initialized and the core takes ownership via its release callback.
        // KIND, attribute tables and callbacks reside in vmlinux for builtin WALT. The
        // comparison module has no exit function and is also resident under normal unload
        // rules. This covers final release, including delayed release after put_failed().
        let result = unsafe { tunables.attr_set().add(policy, &sysfs::KIND, c"walt") };
        if result.is_err() {
            // SAFETY: The only reference is the initial kobject reference after a failed add.
            unsafe {
                tunables.attr_set().put_failed();
                policy.set_data(ptr::null_mut());
            }
        } else {
            core::mem::forget(self);
        }
        result
    }
}

impl Drop for Owned<'_> {
    fn drop(&mut self) {
        let state = self.0;
        // SAFETY: Each successful creation hands off one thread. All async work has been
        // drained before destruction or the state was never published.
        unsafe {
            if let Some(thread) = NonNull::new(addr_of!((*state.0.as_ptr()).thread).read()) {
                Worker::from_raw(state.worker()).flush();
                drop(Thread::from_raw(thread));
                raw::walt_gov_destroy_mutex(state.work_mutex());
            }
            drop(KBox::from_raw(state.0.as_ptr()));
        }
    }
}

fn cached_tunables(cpu: u32) -> Option<Tunables<'static>> {
    let index = PossibleCpu::new(cpu)?;
    // SAFETY: Cache entries live permanently once published, and are accessed under lifecycle
    // serialization. The cache only uses the raw C tunable fields, without a sysfs object.
    let cache = unsafe { index.offset().ptr(addr_of_mut!(CACHE)).read() };
    NonNull::new(cache).map(|cache| Tunables(cache, PhantomData))
}

fn save_cache(policy: Policy<'_>, tunables: Tunables<'_>) {
    let cached = match cached_tunables(policy.cpu()) {
        Some(cached) => cached,
        None => {
            // SAFETY: Unused C tunable fields are zero and the cache is never registered.
            let empty = unsafe { MaybeUninit::<raw::waltgov_tunables>::zeroed().assume_init() };
            let Ok(allocation) = KBox::new(empty, GFP_KERNEL) else {
                return;
            };
            let raw = KBox::into_raw(allocation);
            for cpu in mask_cpus(policy.related_cpus()) {
                // SAFETY: Membership is stable and related policies serialize cache publication.
                unsafe { cpu.offset().ptr(addr_of_mut!(CACHE)).write(raw) };
            }
            // SAFETY: The leaked cache allocation is permanent and non-null.
            Tunables(unsafe { NonNull::new_unchecked(raw) }, PhantomData)
        }
    };
    governor::tunables::copy(tunables, cached);
}

impl Tunables<'_> {
    unsafe fn attr_set(&self) -> Set<'_> {
        // SAFETY: The caller guarantees this is an actual tunable allocation, not a cache.
        unsafe {
            Set::from_raw(NonNull::new_unchecked(addr_of_mut!(
                (*self.0.as_ptr()).attr_set
            )))
        }
    }
}

pub(crate) fn fast_switch_failure() {
    // SAFETY: Preserves the C invariant failure when advertised fast switching is blocked.
    unsafe { raw::walt_gov_bad_fast_switch() };
}

fn errno(result: Result) -> i32 {
    result.map_or_else(|error| error.to_errno(), |()| 0)
}

#[no_mangle]
extern "C" fn waltgov_register() -> i32 {
    errno((|| {
        governor::tunables::init_locks()?;
        // SAFETY: WALT owns the permanent governor descriptor and the generated owner is
        // THIS_MODULE from that same object. Its registration is resident with WALT.
        unsafe { WALT.register(raw::walt_gov_owner()) }
    })())
}

unsafe fn policy_from<'a>(policy: *mut bindings::cpufreq_policy) -> Policy<'a> {
    // SAFETY: CPUFreq invokes the lifecycle callback with a non-null, retained policy.
    unsafe { Policy::from_raw(NonNull::new_unchecked(policy)) }
}

fn attached(policy: Policy<'_>) -> Option<Attached<'_>> {
    NonNull::new(policy.data().cast()).map(|raw| Attached(State(raw, PhantomData)))
}

unsafe extern "C" fn init(raw: *mut bindings::cpufreq_policy) -> i32 {
    // SAFETY: CPUFreq owns the policy and keeps it stable throughout this callback.
    let policy = unsafe { policy_from(raw) };
    if !policy.data().is_null() {
        return EBUSY.to_errno();
    }
    let result = governor::init(policy);
    if let Err(error) = result {
        // SAFETY: This logger only consumes a scalar errno in process context.
        unsafe { super::raw::walt_gov_init_error(error.to_errno()) };
    }
    errno(result)
}

unsafe extern "C" fn exit(raw: *mut bindings::cpufreq_policy) {
    // SAFETY: CPUFreq pins this policy under its lifecycle lock until exit returns.
    if let Some(policy) = attached(unsafe { policy_from(raw) }) {
        policy.detach();
    }
}

unsafe extern "C" fn start(raw: *mut bindings::cpufreq_policy) -> i32 {
    // SAFETY: CPUFreq calls start on a live, initialized policy.
    let Some(policy) = attached(unsafe { policy_from(raw) }) else {
        return EINVAL.to_errno();
    };
    governor::start(&policy);
    0
}

unsafe extern "C" fn stop(raw: *mut bindings::cpufreq_policy) {
    // SAFETY: CPUFreq pins this policy until the last scheduler update has drained.
    if let Some(policy) = attached(unsafe { policy_from(raw) }) {
        governor::stop(&policy);
    }
}

unsafe extern "C" fn limits(raw: *mut bindings::cpufreq_policy) {
    // SAFETY: CPUFreq calls limits under its policy lifecycle protection.
    if let Some(policy) = attached(unsafe { policy_from(raw) }) {
        governor::limits(policy.state());
    }
}

#[no_mangle]
unsafe extern "C" fn waltgov_update_freq(
    callback: *mut raw::waltgov_callback,
    time: u64,
    flags: u32,
) {
    // SAFETY: cb is the first member of the installed per-CPU state and RCU pins its policy.
    let cpu = Cpu(unsafe { NonNull::new_unchecked(callback.cast()) });
    if let Some(state) = cpu.load_policy() {
        governor::update(&Update(State(state, PhantomData), cpu), time, flags);
    }
}

unsafe extern "C" fn run_irq(work: *mut bindings::irq_work) {
    // SAFETY: IRQ work runs outside NMI context and submits only to its own policy's worker.
    // Stop excludes further IRQ submissions and waits for all running IRQ callbacks before
    // cancelling the worker item. Its worker, item, callback and policy data live through
    // that final cancel, and the embedded items stay pinned.
    unsafe {
        let base = work
            .cast::<u8>()
            .sub(offset_of!(raw::waltgov_policy, irq_work))
            .cast();
        let state = State(NonNull::new_unchecked(base), PhantomData);
        Worker::from_raw(state.worker()).queue(&Work::from_raw(state.work()));
    }
}

unsafe extern "C" fn run_work(work: *mut bindings::kthread_work) {
    // SAFETY: The queue owner pins this container until the work callback has finished.
    let base = unsafe {
        work.cast::<u8>()
            .sub(offset_of!(raw::waltgov_policy, work))
            .cast()
    };
    // SAFETY: A worker callback always points into an initialized policy allocation.
    governor::slow_work(State(unsafe { NonNull::new_unchecked(base) }, PhantomData));
}

fn adaptive<R>(cpu: u32, run: impl FnOnce(State<'_>) -> Result<R>) -> Result<R> {
    if walt_disabled() {
        return Err(EAGAIN);
    }
    let cpu = PossibleCpu::new(cpu).ok_or(EFAULT)?;
    let _rcu = rcu::read_lock();
    let state = cpu_slot(cpu).load_policy().ok_or(EINVAL)?;
    run(State(state, PhantomData))
}

lunar::export! {
    fn cpufreq_walt_set_adaptive_freq(cpu: u32, level: u32, low: u32, high: u32) -> i32 => set_adaptive;
}

fn set_adaptive(cpu: u32, level: u32, low: u32, high: u32) -> i32 {
    errno(adaptive(cpu, |state| {
        governor::set_adaptive(state, level, low, high)
    }))
}

lunar::export! {
    unsafe fn cpufreq_walt_get_adaptive_freq(cpu: u32, level: *mut u32, low: *mut u32, high: *mut u32) -> i32 => get_adaptive;
}

unsafe fn get_adaptive(cpu: u32, level: *mut u32, low: *mut u32, high: *mut u32) -> i32 {
    errno(adaptive(cpu, |state| {
        if level.is_null() || low.is_null() || high.is_null() {
            return Err(EINVAL);
        }
        // SAFETY: The calling C API supplies three writable scalar outputs. They may alias,
        // so keep the original write order without creating Rust mutable references.
        unsafe {
            level.write(governor::adaptive_level(state));
            low.write(governor::adaptive_low(state));
            high.write(governor::adaptive_high(state));
        }
        Ok(())
    }))
}

lunar::export! {
    fn cpufreq_walt_reset_adaptive_freq(cpu: u32) -> i32 => reset_adaptive;
}

fn reset_adaptive(cpu: u32) -> i32 {
    errno(adaptive(cpu, |state| {
        governor::reset_adaptive(state);
        Ok(())
    }))
}

#[no_mangle]
unsafe extern "C" fn walt_map_util_freq(
    util: usize,
    state: *mut raw::waltgov_policy,
    cap: usize,
    cpu: i32,
) -> usize {
    if let Some(state) = NonNull::new(state) {
        return governor::map_util_freq(util, State(state, PhantomData), cap);
    }
    let _rcu = rcu::read_lock();
    PossibleCpu::new(cpu as u32)
        .and_then(|cpu| cpu_slot(cpu).load_policy())
        .map_or(0, |state| {
            governor::map_util_freq(util, State(state, PhantomData), cap)
        })
}

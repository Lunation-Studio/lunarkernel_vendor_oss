// SPDX-License-Identifier: GPL-2.0

//! CPU capacity, masks, current-task affinity and the CPU stopper.

use crate::{
    bindings,
    cpumask::{
        Cpumask,
        CpumaskVar, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

#[path = "cpu/per_cpu.rs"]
mod per_cpu;
#[path = "cpu/stop.rs"]
mod stop;

pub use lunar_macros::Plain;
#[doc(hidden)]
pub use per_cpu::__Template;
pub use per_cpu::{
    CpuMaskRef,
    PerCpu,
    PerCpuBox,
    PerCpuOffset,
    PerCpuValue,
    PerCpuVar,
    Plain,
    PossibleCpu, //
};
pub use stop::{
    stop_machine,
    stop_one,
    stop_one_nowait,
    StopWork, //
};

/// Proof that the current task cannot leave its CPU because preemption is disabled: a guard
/// that holds `preempt_disable()` or a raw spinlock.
///
/// [`PerCpuVar::this`] and the other lunar interfaces that need "this CPU" take
/// `&impl Pinned`. The trait is sealed; its implementors are [`PreemptGuard`],
/// [`IrqPreemptGuard`], the guards of [`RawSpin`] and the raw spinlock guards of
/// [`c_owned`](crate::c_owned). None of them is `Send` or `Sync`, so a borrowed pin stays on the
/// task and CPU that made it. [`IrqSaveGuard`] does not implement it: lunar never takes disabled
/// interrupts as proof that preemption is disabled.
///
/// ```ignore
/// // C: preempt_disable(); p = this_cpu_ptr(&hits); ...; preempt_enable();
/// let pin = lunar::sync::PreemptGuard::new();
/// HITS.this(&pin).fetch_add(1, Ordering::Relaxed);
/// ```
///
/// [`PreemptGuard`]: crate::sync::PreemptGuard
/// [`IrqPreemptGuard`]: crate::sync::IrqPreemptGuard
/// [`IrqSaveGuard`]: crate::sync::IrqSaveGuard
/// [`RawSpin`]: crate::sync::RawSpin
pub trait Pinned: pinned::Sealed {}

pub(crate) mod pinned {
    /// Only lunar's guards that hold preemption disabled implement [`super::Pinned`].
    pub trait Sealed {}
}

/// The CPU that a pinned task runs on (C `smp_processor_id()`), stable while `pin` lives.
///
/// ```ignore
/// // C: raw_spin_lock_irqsave(&lock, flags); cpu = smp_processor_id();
/// let guard = LOCK.lock_irqsave();
/// let cpu = lunar::cpu::this(&guard).id();
/// ```
#[inline(always)]
pub fn this(_pin: &impl Pinned) -> PossibleCpu {
    // SAFETY: a CPU that runs a task is online, so it is possible; the pin holds preemption
    // disabled, so the task cannot migrate and the CPU stays current.
    unsafe { PossibleCpu::new_unchecked(raw_id()) }
}

/// Reads the current CPU index on arm64 while the caller pins execution to the CPU.
///
/// # Safety
/// The caller must prevent migration, for example by holding an IRQ-save raw spinlock.
#[cfg(CONFIG_ARM64)]
#[inline(always)]
pub unsafe fn current_cpu_id() -> u32 {
    raw_id()
}

/// The CPU that the running task is on, which may change right after the call (C
/// `raw_smp_processor_id()`).
#[inline(always)]
pub(crate) fn raw_id() -> u32 {
    #[cfg(CONFIG_ARM64)]
    // SAFETY: The scheduler sets the field before the task runs on a CPU; a stale value still
    // names a possible CPU.
    let cpu = unsafe { core::ptr::addr_of!((*thread_info()).cpu).read_volatile() };
    #[cfg(not(CONFIG_ARM64))]
    // SAFETY: An FFI call with no requirements.
    let cpu = unsafe { bindings::shim_raw_cpu() };
    cpu
}

/// The running task's `thread_info` (C `current_thread_info()` on arm64).
#[cfg(CONFIG_ARM64)]
#[inline(always)]
pub(crate) fn thread_info() -> *mut bindings::thread_info {
    let task: *mut bindings::task_struct;
    // SAFETY: arm64 Linux keeps the running task in SP_EL0 while it runs kernel code. The
    // value stays the same for as long as the code runs on this task, so the compiler may reuse
    // it (`pure`), as with the non-volatile asm of C `get_current()`.
    unsafe {
        core::arch::asm!(
            "mrs {task}, sp_el0",
            task = out(reg) task,
            options(pure, nomem, nostack, preserves_flags),
        )
    };
    // SAFETY: The running task is live, and its `thread_info` is a field of it.
    unsafe { core::ptr::addr_of_mut!((*task).thread_info) }
}

/// Architectural capacity; returns zero for a CPU outside the system's CPU bound.
pub fn capacity(cpu: u32) -> usize {
    // SAFETY: both helpers require no lock; validate before indexing per-CPU storage.
    unsafe {
        if cpu >= bindings::shim_nr_cpu_ids() {
            return 0;
        }
        bindings::shim_cpu_capacity(cpu)
    }
}

/// Iterates boot-time possible CPUs. The mask does not require a hotplug read lock.
pub fn possible_cpus() -> impl Iterator<Item = u32> {
    PossibleCpus(0)
}

struct PossibleCpus(u32);

impl Iterator for PossibleCpus {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        // SAFETY: start is a CPU index or the bound; the helper never indexes start directly.
        let cpu = unsafe { bindings::shim_next_possible_cpu(self.0) };
        // SAFETY: immutable system bound.
        if cpu >= unsafe { bindings::shim_nr_cpu_ids() } {
            None
        } else {
            self.0 = cpu + 1;
            Some(cpu)
        }
    }
}

/// Takes an owned online-mask snapshot, holding CPU hotplug protection internally.
///
/// May allocate and sleep. Hotplug can change the online mask immediately afterwards.
pub fn online_mask() -> Result<CpumaskVar> {
    let mask = CpumaskVar::new_zero(GFP_KERNEL)?;
    // SAFETY: mask is exclusively owned and initialized; the helper holds cpus_read_lock.
    unsafe { bindings::shim_online_mask(mask.as_raw()) };
    Ok(mask)
}

/// Copies the online mask into owned storage with the original C cpumask_copy semantics.
///
/// This takes no hotplug lock and may race CPU hotplug; the result is only an approximate
/// snapshot, as in C callers that copy cpu_online_mask without hotplug protection.
pub fn copy_online_mask_relaxed(destination: &mut Cpumask) {
    // SAFETY: destination is exclusively owned; the C helper copies the live global mask
    // without creating Rust references to its concurrently changing words.
    unsafe {
        crate::compat::cpumask_copy(
            destination.as_raw(),
            core::ptr::addr_of!(bindings::__cpu_online_mask),
        );
    }
}

/// Sets current's affinity. Call in process context without scheduler or hotplug locks held.
pub fn set_current_affinity(mask: &Cpumask) -> Result {
    // SAFETY: mask remains readable throughout the synchronous call.
    to_result(unsafe { bindings::shim_set_current_affinity(mask.as_raw()) })
}

/// A CPU hotplug read section. The snapshot excludes CPU online and offline transitions.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
pub struct OnlineCpus(core::marker::PhantomData<*mut ()>);

#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
impl OnlineCpus {
    /// Copies the hotplug-protected online mask without allocating.
    pub fn copy_mask(&self, destination: &mut Cpumask) {
        copy_online_mask_relaxed(destination);
    }
}

#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
impl Drop for OnlineCpus {
    fn drop(&mut self) {
        // SAFETY: construction acquired the read lock on this task.
        unsafe { bindings::cpus_read_unlock() };
    }
}

/// Runs an operation with CPU hotplug held for reading. The closure may sleep, but must not
/// set task affinity or take the hotplug lock again. Use only in process context.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
pub fn with_online_cpus<R>(run: impl FnOnce(&OnlineCpus) -> R) -> R {
    // SAFETY: the guard balances acquisition, cannot leave the calling task, and is not exposed
    // by value to the supplied closure.
    unsafe { bindings::cpus_read_lock() };
    run(&OnlineCpus(core::marker::PhantomData))
}

/// Runs `run` on `cpu` and waits for it to finish (C `smp_call_function_single(.., 1)`).
///
/// `run` runs in hardirq context on that CPU, or with IRQs disabled when `cpu` is the calling
/// CPU: it must not sleep or take a lock that the caller holds. Returns `EBUSY`, without sending
/// anything, outside task context or with IRQs disabled, where waiting for the other CPU can
/// deadlock (C warns there and still sends); `ENXIO` when `cpu` is not online.
pub fn call_on(cpu: u32, run: &(impl Fn() + Sync)) -> Result {
    if !crate::task::in_task() || crate::task::irqs_disabled() {
        return Err(EBUSY);
    }
    call_on_raw(cpu, run)
}

fn call_on_raw<F: Fn() + Sync>(cpu: u32, run: &F) -> Result {
    // SAFETY: task context with IRQs enabled, as checked by the caller. The call waits, so the
    // borrow of run outlives every use of the info pointer; F is Sync for the other CPU.
    to_result(unsafe {
        bindings::smp_call_function_single(
            cpu as crate::ffi::c_int,
            Some(call_trampoline::<F>),
            core::ptr::from_ref(run).cast_mut().cast(),
            1,
        )
    })
}

/// # Safety
/// info is the `&F` of a caller that waits until this call returns.
unsafe extern "C" fn call_trampoline<F: Fn() + Sync>(info: *mut crate::ffi::c_void) {
    // SAFETY: the waiting caller keeps the closure borrowed; F is Sync.
    let run = unsafe { &*info.cast_const().cast::<F>() };
    run();
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_AFFINITY_SNAPSHOT)]
impl OnlineCpus {
    /// Runs `run` on every online CPU and waits for all of them (C `on_each_cpu(.., 1)`).
    ///
    /// `run` runs in hardirq context on the other CPUs and with IRQs disabled on the calling
    /// one: it must not sleep. Returns `EBUSY`, without running anything, outside task context
    /// or with IRQs disabled, where waiting for the other CPUs can deadlock.
    pub fn on_each(&self, run: &(impl Fn() + Sync)) -> Result {
        if !crate::task::in_task() || crate::task::irqs_disabled() {
            return Err(EBUSY);
        }
        self.on_each_raw(run);
        Ok(())
    }

    fn on_each_raw<F: Fn() + Sync>(&self, run: &F) {
        // SAFETY: task context with IRQs enabled, as checked by the caller; the hotplug read
        // lock that self proves keeps the online mask stable. The call waits, so the borrow of
        // run outlives every use of the info pointer.
        unsafe {
            bindings::on_each_cpu_cond_mask(
                None,
                Some(call_trampoline::<F>),
                core::ptr::from_ref(run).cast_mut().cast(),
                true,
                core::ptr::addr_of!(bindings::__cpu_online_mask),
            )
        };
    }

    /// Whether every present CPU is online (C `cpumask_equal(cpu_present_mask,
    /// cpu_online_mask)`), stable while this hotplug read section lasts.
    pub fn all_present(&self) -> bool {
        // SAFETY: the hotplug read lock that self proves is held; the helper only reads masks.
        unsafe { bindings::cpus_all_present() }
    }
}

// Keep new items with impl blocks after the original impls: their order participates in Rust
// export names.
/// A CPU number that C reads back from a hook (`int *cpu` in the hook's prototype).
///
/// C uses the value it finds as a CPU index without checking it (for example
/// `per_cpu(hrtimer_bases, cpu)` after `android_rvh_get_nohz_timer_target`), so a hook can only
/// store a [`PossibleCpu`] into it. Leaving it unchanged keeps the value C put there (`-1` or
/// `nr_cpu_ids` for "no choice", the current CPU for the timer target).
///
/// A possible CPU only keeps memory safe. Some C paths also trust the value without checking it
/// again, as the stock code that a hook replaces would have picked it: the realtime push after
/// `android_rvh_find_lowest_rq` takes it as an active CPU that the task may run on, and the timer
/// base after `android_rvh_get_nohz_timer_target` as an online housekeeping CPU
/// (`HK_TYPE_TIMER`).
///
/// ```ignore
/// // C: static void pick(void *data, ..., int *new_cpu) { *new_cpu = cpu; }
/// #[lunar::hook(android_rvh_select_task_rq_fair)]
/// fn pick(_: &(), task: &Task, prev: i32, sd_flag: i32, wake_flags: i32, new_cpu: &mut cpu::Slot) {
///     if let Some(cpu) = PossibleCpu::new(task.cpu()) {
///         new_cpu.set(cpu);
///     }
/// }
/// ```
#[repr(transparent)]
pub struct Slot(crate::ffi::c_int);

impl Slot {
    /// The slot behind a hook's `int *` output, for a hook table entry.
    ///
    /// # Safety
    /// C must accept the value that `value` holds now as this output's result: a slot is only
    /// ever written through [`set`](Self::set), so every value it can hold is this one or a
    /// possible CPU.
    #[doc(hidden)]
    #[inline]
    pub unsafe fn from_mut(value: &mut crate::ffi::c_int) -> &mut Self {
        // SAFETY: `Slot` is a transparent wrapper of the C int; the exclusive borrow carries over.
        unsafe { &mut *(value as *mut crate::ffi::c_int).cast::<Self>() }
    }

    /// The value now in the slot, as C put it there or a hook stored it.
    #[inline]
    pub fn raw(&self) -> i32 {
        self.0
    }

    /// The CPU in the slot, or `None` when it holds no possible CPU (`-1`, `nr_cpu_ids`).
    #[inline]
    pub fn get(&self) -> Option<PossibleCpu> {
        u32::try_from(self.0).ok().and_then(PossibleCpu::new)
    }

    /// Stores `cpu` for C to use.
    #[inline]
    pub fn set(&mut self, cpu: PossibleCpu) {
        // A possible CPU is below nr_cpu_ids, which fits in an int.
        self.0 = cpu.id() as crate::ffi::c_int;
    }
}

/// A CPU capacity that C reads back from `android_rvh_update_cpu_capacity` (`unsigned long
/// *capacity`).
///
/// C divides by the value and by group sums of it (the capacities that load balancing averages
/// over), and clamps it to at least 1 just before the hook. A hook can only store a capacity from
/// 1 to `SCHED_CAPACITY_SCALE` (1024), the range of a CPU's capacity, so the sums cannot wrap to
/// zero either.
///
/// ```ignore
/// // C: static void cap(void *data, int cpu, unsigned long *capacity) { *capacity = min(*capacity, limit); }
/// #[lunar::hook(android_rvh_update_cpu_capacity)]
/// fn cap(_: &(), cpu: i32, capacity: &mut cpu::CapacitySlot) {
///     capacity.set(capacity.get().min(LIMIT));
/// }
/// ```
#[repr(transparent)]
pub struct CapacitySlot(crate::ffi::c_ulong);

// C SCHED_CAPACITY_SCALE: 1 << SCHED_FIXEDPOINT_SHIFT, fixed at 10.
const CAPACITY_SCALE: usize = 1 << 10;

impl CapacitySlot {
    /// The slot behind the hook's `unsigned long *` output, for a hook table entry.
    ///
    /// C passes a value from 1 to `SCHED_CAPACITY_SCALE`; one outside that range, which only
    /// another probe of the hook can leave there, is clamped into it first.
    #[doc(hidden)]
    #[inline]
    pub fn from_mut(value: &mut crate::ffi::c_ulong) -> &mut Self {
        *value = (*value).clamp(1, CAPACITY_SCALE);
        // SAFETY: `CapacitySlot` is a transparent wrapper of the C value; the exclusive borrow
        // carries over.
        unsafe { &mut *(value as *mut crate::ffi::c_ulong).cast::<Self>() }
    }

    /// The capacity now in the slot, as C computed it or a hook stored it.
    #[inline]
    pub fn get(&self) -> core::num::NonZeroUsize {
        core::num::NonZeroUsize::new(self.0).unwrap_or(core::num::NonZeroUsize::MIN)
    }

    /// Stores `capacity` for C to use, at most `SCHED_CAPACITY_SCALE` (1024).
    #[inline]
    pub fn set(&mut self, capacity: core::num::NonZeroUsize) {
        self.0 = capacity.get().min(CAPACITY_SCALE);
    }
}

/// The idle load balancer that C reads back from `android_rvh_find_new_ilb` (`int *new_ilb`).
///
/// Like a [`Slot`], it takes a [`PossibleCpu`]; leaving it unchanged keeps `nr_cpu_ids`, which
/// lets C pick the CPU itself. C also accepts a negative value there: `find_new_ilb()` returns
/// it as is and `kick_ilb()` then kicks no CPU, so [`clear`](Self::clear) stores `-1`.
#[repr(transparent)]
pub struct IlbSlot(crate::ffi::c_int);

impl IlbSlot {
    /// The slot behind the hook's `int *` output, for a hook table entry.
    ///
    /// # Safety
    /// C must accept the value that `value` holds now as this output's result: a slot is only
    /// ever written through [`set`](Self::set) and [`clear`](Self::clear), so every value it can
    /// hold is this one, a possible CPU or `-1`.
    #[doc(hidden)]
    #[inline]
    pub unsafe fn from_mut(value: &mut crate::ffi::c_int) -> &mut Self {
        // SAFETY: `IlbSlot` is a transparent wrapper of the C int; the exclusive borrow carries
        // over.
        unsafe { &mut *(value as *mut crate::ffi::c_int).cast::<Self>() }
    }

    /// The value now in the slot, as C put it there or a hook stored it.
    #[inline]
    pub fn raw(&self) -> i32 {
        self.0
    }

    /// Stores `cpu` for C to kick.
    #[inline]
    pub fn set(&mut self, cpu: PossibleCpu) {
        // A possible CPU is below nr_cpu_ids, which fits in an int.
        self.0 = cpu.id() as crate::ffi::c_int;
    }

    /// Stores `-1`: no CPU balances for the idle ones this time.
    #[inline]
    pub fn clear(&mut self) {
        self.0 = -1;
    }
}

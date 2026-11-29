// SPDX-License-Identifier: GPL-2.0-only

//! Per-CPU cycle storage and the IRQ-saving lock and cpufreq hook boundaries.

use super::generated;
pub(crate) use super::possible_cpus;
use core::{
    marker::PhantomData,
    ptr::addr_of_mut,
    sync::atomic::{
        AtomicU32,
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use kernel::bindings::{
    self,
    cpufreq_policy,
    rwlock_t, //
};
use lunar::ffi::c_void;
use lunar::{
    cpu::{
        CpuMaskRef,
        PerCpuValue,
        PossibleCpu, //
    },
    sync::IrqSaveSpinGuard, //
};

pub(crate) const CAPACITY_SHIFT: u32 = bindings::SCHED_CAPACITY_SHIFT;

#[cfg(any(
    CONFIG_PREEMPT_RT,
    CONFIG_INLINE_READ_LOCK_IRQSAVE,
    CONFIG_INLINE_READ_UNLOCK_IRQRESTORE
))]
#[inline(always)]
unsafe extern "C" fn read_lock(lock: *mut rwlock_t) -> usize {
    // SAFETY: The guard's caller supplied a live, initialized reader-writer lock.
    unsafe { generated::walt_cycle_read_lock(lock) }
}

#[cfg(any(
    CONFIG_PREEMPT_RT,
    CONFIG_INLINE_READ_LOCK_IRQSAVE,
    CONFIG_INLINE_READ_UNLOCK_IRQRESTORE
))]
#[inline(always)]
unsafe extern "C" fn read_unlock(lock: *mut rwlock_t, flags: usize) {
    // SAFETY: The guard supplies the flags saved when acquiring this lock on the same CPU.
    unsafe { generated::walt_cycle_read_unlock(lock, flags) };
}

#[inline(always)]
unsafe extern "C" fn write_lock(lock: *mut rwlock_t) -> usize {
    // SAFETY: The guard's caller supplied a live, initialized reader-writer lock.
    unsafe { generated::walt_cycle_write_lock(lock) }
}

#[inline(always)]
unsafe extern "C" fn write_unlock(lock: *mut rwlock_t, flags: usize) {
    // SAFETY: The guard supplies the flags saved when acquiring this lock on the same CPU.
    unsafe { generated::walt_cycle_write_unlock(lock, flags) };
}

struct State {
    cycles: AtomicU64,
    last: AtomicU64,
    frequency: AtomicU32,
    multiplier: AtomicU32,
}

#[link_section = ".data..percpu"]
static CYCLES: PerCpuValue<State> = PerCpuValue::new(State {
    cycles: AtomicU64::new(0),
    last: AtomicU64::new(0),
    frequency: AtomicU32::new(0),
    multiplier: AtomicU32::new(0),
});

pub(crate) struct Slot {
    state: &'static State,
    lock: *mut rwlock_t,
}

#[inline(always)]
pub(crate) fn slot(cpu: PossibleCpu) -> Slot {
    let offset = cpu.offset();
    // SAFETY: The offset selects permanent initialized per-CPU storage for this possible CPU.
    unsafe {
        Slot {
            state: &*CYCLES.slot(offset),
            lock: offset.ptr(addr_of_mut!(generated::walt_cycle_lock)),
        }
    }
}

impl Slot {
    pub(crate) fn init_lock(&self) {
        // SAFETY: WALT's initialization runs once, before publishing the counter or hook.
        unsafe { generated::walt_cycle_lock_init(self.lock) };
    }

    pub(crate) fn reset(&self) {
        self.state.last.store(0, Relaxed);
        self.state.cycles.store(0, Relaxed);
    }

    pub(crate) fn set_frequency(&self, frequency: u32) {
        self.state.frequency.store(frequency, Relaxed);
    }

    pub(crate) fn set_multiplier(&self, multiplier: u32) {
        self.state.multiplier.store(multiplier, Relaxed);
    }

    #[inline(always)]
    pub(crate) fn read(&self) -> LockedState<false> {
        #[cfg(all(
            not(CONFIG_PREEMPT_RT),
            not(CONFIG_INLINE_READ_LOCK_IRQSAVE),
            not(CONFIG_INLINE_READ_UNLOCK_IRQRESTORE)
        ))]
        let (acquire, release) = (
            bindings::_raw_read_lock_irqsave,
            bindings::_raw_read_unlock_irqrestore,
        );
        #[cfg(any(
            CONFIG_PREEMPT_RT,
            CONFIG_INLINE_READ_LOCK_IRQSAVE,
            CONFIG_INLINE_READ_UNLOCK_IRQRESTORE
        ))]
        let (acquire, release) = (read_lock, read_unlock);

        // SAFETY: The counter is installed only after all locks have been initialized.
        let lock = unsafe { IrqSaveSpinGuard::acquire(self.lock, acquire, release) };
        LockedState {
            state: self.state,
            _lock: lock,
        }
    }

    #[inline(always)]
    pub(crate) fn write(&self) -> LockedState<true> {
        // SAFETY: The transition hook is registered after all locks have been initialized.
        let lock = unsafe { IrqSaveSpinGuard::acquire(self.lock, write_lock, write_unlock) };
        LockedState {
            state: self.state,
            _lock: lock,
        }
    }
}

pub(crate) struct LockedState<const WRITE: bool> {
    state: &'static State,
    _lock: IrqSaveSpinGuard<rwlock_t>,
}

impl<const WRITE: bool> LockedState<WRITE> {
    #[inline(always)]
    pub(crate) fn cycles(&self) -> u64 {
        self.state.cycles.load(Relaxed)
    }

    #[inline(always)]
    pub(crate) fn last(&self) -> u64 {
        self.state.last.load(Relaxed)
    }

    #[inline(always)]
    pub(crate) fn multiplier(&self) -> u32 {
        self.state.multiplier.load(Relaxed)
    }
}

impl LockedState<true> {
    pub(crate) fn set(&self, cycles: u64, now: u64) {
        self.state.cycles.store(cycles, Relaxed);
        self.state.last.store(now, Relaxed);
    }
}

pub(crate) struct Transition<'a>(*mut cpufreq_policy, PhantomData<&'a ()>);

impl Transition<'_> {
    pub(crate) fn frequency(&self) -> u32 {
        // SAFETY: The cpufreq hook retains this policy throughout the transition.
        unsafe {
            self.0
                .cast::<u8>()
                .add(generated::walt_cpufreq_abi_WALT_POLICY_CUR as usize)
                .cast::<u32>()
                .read_volatile()
        }
    }

    pub(crate) fn related_cpus(&self) -> impl Iterator<Item = PossibleCpu> + '_ {
        // SAFETY: The cpufreq transition keeps the related mask live and stable.
        let mask = unsafe {
            let slot = self
                .0
                .cast::<u8>()
                .add(generated::walt_cpufreq_abi_WALT_POLICY_RELATED as usize);
            #[cfg(CONFIG_CPUMASK_OFFSTACK)]
            let ptr = slot.cast::<*const bindings::cpumask>().read();
            #[cfg(not(CONFIG_CPUMASK_OFFSTACK))]
            let ptr = slot.cast::<bindings::cpumask>();
            CpuMaskRef::from_raw(ptr)
        };
        mask.iter().map(|cpu| {
            // SAFETY: A policy's related CPUs are all possible CPUs.
            unsafe { PossibleCpu::new_unchecked(cpu) }
        })
    }
}

pub(crate) fn clock() -> u64 {
    // SAFETY: The scheduler clock can be sampled in the cpufreq transition hook.
    unsafe { generated::sched_clock() }
}

pub(crate) fn quick_get(cpu: PossibleCpu) -> u32 {
    // SAFETY: cpufreq_quick_get accepts a possible CPU from process context.
    unsafe { generated::cpufreq_quick_get(cpu.id()) }
}

pub(crate) fn publish_counter() {
    // SAFETY: Initialization owns publication and runs after the per-CPU locks are ready.
    unsafe {
        generated::walt_get_cycle_counts_cb = Some(walt_cpu_cycle_counter);
        generated::use_cycle_counter = true;
        bindings::complete(addr_of_mut!(generated::walt_get_cycle_counts_cb_completion));
    }
}

pub(crate) fn register_transition() {
    // SAFETY: This builtin probe remains live for the lifetime of the restricted hook.
    unsafe { generated::walt_register_transition(Some(generated::walt_cpufreq_transition)) };
}

#[no_mangle]
extern "C" fn walt_cpu_cycle_counter(cpu: i32, now: u64) -> u64 {
    PossibleCpu::new(cpu as u32).map_or(0, |cpu| crate::walt_cycles::read(cpu, now))
}

#[no_mangle]
extern "C" fn walt_cycle_counter_init() {
    crate::walt_cycles::init();
}

#[no_mangle]
extern "C" fn walt_cpufreq_transition_rust(_unused: *mut c_void, policy: *mut cpufreq_policy) {
    crate::walt_cycles::transition(Transition(policy, PhantomData));
}

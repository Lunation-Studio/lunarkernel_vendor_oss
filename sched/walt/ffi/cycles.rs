// SPDX-License-Identifier: GPL-2.0-only

//! Per-CPU cycle storage and the IRQ-saving lock and cpufreq hook boundaries.

use core::{
    marker::PhantomData,
    ptr::addr_of_mut,
    sync::atomic::{
        AtomicBool,
        AtomicPtr,
        AtomicU32,
        AtomicU64,
        Ordering::Relaxed, //
    }, //
};
use lunar::bindings::{
    self,
    cpufreq_policy, //
};
use lunar::c_owned::{
    ReadIrqGuard,
    RwLock,
    WriteIrqGuard, //
};
use lunar::cpu::{
    CpuMaskRef,
    PerCpuValue,
    PossibleCpu, //
};
use lunar::ffi::c_void;

use super::generated;
pub(crate) use super::possible_cpus;

pub(crate) const CAPACITY_SHIFT: u32 = bindings::SCHED_CAPACITY_SHIFT;

struct State {
    cycles: AtomicU64,
    last: AtomicU64,
    frequency: AtomicU32,
    multiplier: AtomicU32,
}

pub(crate) struct Slot {
    state: &'static State,
    lock: &'static RwLock,
}

impl Slot {
    pub(crate) fn init_lock(&self) {
        // SAFETY: WALT's initialization runs once, before publishing the counter or hook.
        unsafe { self.lock.init(c"lock", lunar::sync::static_lock_class!()) };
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

    /// Takes the read side; the counter is installed only after all locks are initialized.
    #[inline(always)]
    pub(crate) fn read(&self) -> LockedState<ReadIrqGuard<'static>> {
        LockedState {
            state: self.state,
            _lock: self.lock.read_irqsave(),
        }
    }

    /// Takes the write side; the transition hook is registered after all locks are initialized.
    #[inline(always)]
    pub(crate) fn write(&self) -> LockedState<WriteIrqGuard<'static>> {
        LockedState {
            state: self.state,
            _lock: self.lock.write_irqsave(),
        }
    }
}

pub(crate) struct LockedState<Guard> {
    state: &'static State,
    _lock: Guard,
}

impl<Guard> LockedState<Guard> {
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

impl LockedState<WriteIrqGuard<'static>> {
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

#[link_section = ".data..percpu"]
static CYCLES: PerCpuValue<State> = PerCpuValue::new(State {
    cycles: AtomicU64::new(0),
    last: AtomicU64::new(0),
    frequency: AtomicU32::new(0),
    multiplier: AtomicU32::new(0),
});

lunar::percpu_rwlock!(walt_cycle_lock);

#[inline(always)]
pub(crate) fn slot(cpu: PossibleCpu) -> Slot {
    let offset = cpu.offset();
    // SAFETY: The offset selects permanent per-CPU storage for this possible CPU: the cycle
    // state is initialized, and the lock is initialized before the counter or hook can take it.
    unsafe {
        Slot {
            state: &*CYCLES.slot(offset),
            lock: RwLock::from_raw(offset.ptr(addr_of_mut!(generated::walt_cycle_lock))),
        }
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
    let counter: extern "C" fn(i32, u64) -> u64 = walt_cpu_cycle_counter;
    // SAFETY: Initialization owns publication and runs after the per-CPU locks are ready. The
    // callback slot and the flag are permanent C storage that C reads with plain loads, so
    // they are written with relaxed atomic stores, as the plain C stores did.
    unsafe {
        AtomicPtr::<c_void>::from_ptr(addr_of_mut!(generated::walt_get_cycle_counts_cb).cast())
            .store(counter as *mut c_void, Relaxed);
        AtomicBool::from_ptr(addr_of_mut!(generated::use_cycle_counter)).store(true, Relaxed);
        bindings::complete(addr_of_mut!(generated::walt_get_cycle_counts_cb_completion));
    }
}

pub(crate) fn register_transition() {
    // SAFETY: This builtin probe remains live for the lifetime of the restricted hook.
    unsafe { generated::walt_register_transition(Some(generated::walt_cpufreq_transition)) };
}

#[no_mangle]
extern "C" fn walt_cpu_cycle_counter(cpu: i32, now: u64) -> u64 {
    PossibleCpu::new(cpu as u32).map_or(0, |cpu| crate::cycles::read(cpu, now))
}

#[no_mangle]
extern "C" fn walt_cycle_counter_init() {
    crate::cycles::init();
}

#[lunar::c_fn(walt_cpufreq_transition)]
fn walt_cpufreq_transition_rust(_unused: *mut c_void, policy: *mut cpufreq_policy) {
    crate::cycles::transition(Transition(policy, PhantomData));
}

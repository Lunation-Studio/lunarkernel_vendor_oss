// SPDX-License-Identifier: GPL-2.0

//! The energy model of the CPUs (`include/linux/energy_model.h`), read-only.
//!
//! A CPU's performance domain ([`Pd`]) is registered once, by the cpufreq driver, and never
//! unregistered: `em_dev_unregister_perf_domain()` returns at once for CPU devices. Its table of
//! performance states is replaced under RCU when the model is updated at run time, so
//! [`Pd::states`] borrows the table for an RCU read-side guard.

use crate::{
    bindings,
    cpu::PossibleCpu,
    cpumask::Cpumask,
    sync::{
        rcu,
        read_once, //
    }, //
};
use core::{
    mem::offset_of,
    ptr::addr_of,
    slice, //
};
use kernel::types::Opaque;

/// A performance domain (`struct em_perf_domain`): CPUs that change frequency together.
#[repr(transparent)]
pub struct Pd(Opaque<bindings::em_perf_domain>);

impl Pd {
    /// The performance domain of `cpu`, as C `em_cpu_get(cpu)`, or `None` without an energy
    /// model for it.
    ///
    /// ```ignore
    /// use lunar::{cpu::PossibleCpu, em, sync::rcu};
    ///
    /// fn max_frequency(cpu: PossibleCpu) -> Option<usize> {
    ///     let pd = em::Pd::of(cpu)?;
    ///     let guard = rcu::read_lock();
    ///     pd.states(&guard).last().map(|ps| ps.frequency())
    /// }
    /// ```
    ///
    /// The matching C:
    ///
    /// ```c
    /// pd = em_cpu_get(cpu);
    /// if (!pd)
    ///         return 0;
    /// rcu_read_lock();
    /// table = em_perf_state_from_pd(pd);
    /// freq = table[pd->nr_perf_states - 1].frequency;
    /// rcu_read_unlock();
    /// ```
    #[inline]
    pub fn of(cpu: PossibleCpu) -> Option<&'static Pd> {
        // SAFETY: an exported call that takes any CPU number.
        let pd = unsafe { bindings::em_cpu_get(cpu.id() as i32) };
        // SAFETY: a CPU's performance domain is never freed. `em_dev_unregister_perf_domain()`
        // returns early for CPU devices, and the only other `kfree()` of a domain is the error
        // path of `em_create_pd()`, before the domain is published to the CPU devices.
        (!pd.is_null()).then(|| unsafe { &*pd.cast::<Pd>() })
    }

    /// The CPUs of the domain, as C `em_span_cpus(pd)`.
    #[inline]
    pub fn span(&self) -> &Cpumask {
        // SAFETY: `cpus` is the trailing `unsigned long` array that `to_cpumask()` casts to a
        // cpumask; it is filled before the domain is published and not changed afterwards.
        unsafe { Cpumask::as_ref(addr_of!((*self.0.get()).cpus).cast()) }
    }

    /// The performance states, by ascending performance, as C `em_perf_state_from_pd(pd)` with
    /// `pd->nr_perf_states` entries.
    ///
    /// ```ignore
    /// let guard = rcu::read_lock();
    /// for ps in pd.states(&guard) {} // for (i = 0; i < pd->nr_perf_states; i++) table[i]
    /// ```
    #[inline]
    pub fn states<'g>(&self, _rcu: &'g rcu::Guard) -> &'g [PerfState] {
        const TABLE: usize = offset_of!(bindings::em_perf_domain, em_table);
        let pd = self.0.get();
        // SAFETY: the domain is never freed; `em_table` is a naturally aligned pointer. One
        // READ_ONCE, as the `rcu_dereference()` in `em_perf_state_from_pd()`.
        let table = unsafe { read_once::read_word::<TABLE>(pd.cast()) };
        let table = table as *const bindings::em_perf_table;
        // SAFETY: `nr_perf_states` is set before the domain is published and every table of the
        // domain has that many states (`em_table_alloc()`). A replaced table is freed with
        // `kfree_rcu()` once its last reference is put, so it outlives the RCU read lock held
        // for 'g. `PerfState` is a transparent wrapper of `struct em_perf_state`.
        unsafe {
            let len = (*pd).nr_perf_states as usize;
            slice::from_raw_parts(addr_of!((*table).state).cast::<PerfState>(), len)
        }
    }
}

/// `EM_PERF_STATE_INEFFICIENT`, a function-like macro (`BIT(0)`) that bindgen does not expand.
const INEFFICIENT: usize = bindings::lunar_topology_layout_LUNAR_TOPO_EM_INEFFICIENT as usize;

/// One performance state of a [`Pd`] (`struct em_perf_state`).
///
/// Each getter is one `READ_ONCE`: registration and the chip-binning update set fields of a
/// table that readers may already see.
#[repr(transparent)]
pub struct PerfState(Opaque<bindings::em_perf_state>);

macro_rules! perf_state_field {
    ($(#[$doc:meta])+ $name:ident) => {
        $(#[$doc])+
        #[inline]
        pub fn $name(&self) -> usize {
            const OFFSET: usize = offset_of!(bindings::em_perf_state, $name);
            // SAFETY: the borrow keeps the table allocated; the field is an aligned
            // `unsigned long`.
            unsafe { read_once::read_word::<OFFSET>(self.0.get().cast()) }
        }
    };
}

impl PerfState {
    perf_state_field!(
        /// The CPU frequency in kHz (`ps->frequency`).
        frequency
    );

    perf_state_field!(
        /// The power at this frequency (`ps->power`), in microwatts unless the model is
        /// artificial.
        power
    );

    perf_state_field!(
        /// The CPU performance (capacity) at this frequency (`ps->performance`).
        performance
    );

    perf_state_field!(
        /// The energy cost coefficient (`ps->cost`): `10 * power / performance`, or the driver's
        /// `get_cost()` for an artificial model.
        cost
    );

    perf_state_field!(
        /// The `EM_PERF_STATE_*` flags (`ps->flags`); see [`PerfState::inefficient`].
        flags
    );

    /// Whether a higher state costs less energy, as C `ps->flags & EM_PERF_STATE_INEFFICIENT`.
    #[inline]
    pub fn inefficient(&self) -> bool {
        self.flags() & INEFFICIENT != 0
    }
}

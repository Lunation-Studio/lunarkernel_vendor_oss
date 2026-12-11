// SPDX-License-Identifier: GPL-2.0

//! Scheduling domains and root domains.
//!
//! Both are read-only views. A CPU's domains are published under RCU and freed after a grace
//! period, so [`domains`] borrows them for an RCU read-side guard. A runqueue's root domain is
//! only replaced under that runqueue's lock, so [`RqLocked::rd`] borrows it for the lock proof.

use super::RqLocked;
use crate::{
    bindings,
    cpu::PossibleCpu,
    cpumask::{
        Cpumask,
        CpumaskVar, //
    },
    sync::{
        rcu,
        read_once, //
    }, //
};
use core::{
    marker::PhantomData,
    ptr::addr_of, //
};
use kernel::types::Opaque;

const RQ_SD: usize = bindings::lunar_topology_layout_LUNAR_TOPO_RQ_SD as usize;
const RQ_RD: usize = bindings::lunar_topology_layout_LUNAR_TOPO_RQ_RD as usize;
const RD_SPAN: usize = bindings::lunar_topology_layout_LUNAR_TOPO_RD_SPAN as usize;
const RD_OVERLOADED: usize = bindings::lunar_topology_layout_LUNAR_TOPO_RD_OVERLOADED as usize;

const RD_OVERUTILIZED: usize = bindings::lunar_topology_layout_LUNAR_TOPO_RD_OVERUTILIZED as usize;

// The Rust types read at the Clang offsets have the C field sizes.
const _: () = {
    assert!(
        size_of::<*mut bindings::sched_domain>()
            == bindings::lunar_topology_layout_LUNAR_TOPO_RQ_SD_SIZE as usize
    );
    assert!(size_of::<*mut bindings::sched_domain>() == size_of::<usize>());
    assert!(
        size_of::<*mut bindings::root_domain>()
            == bindings::lunar_topology_layout_LUNAR_TOPO_RQ_RD_SIZE as usize
    );
    assert!(
        size_of::<CpumaskVar>() == bindings::lunar_topology_layout_LUNAR_TOPO_RD_SPAN_SIZE as usize
    );
    assert!(bindings::lunar_topology_layout_LUNAR_TOPO_RD_OVERLOADED_SIZE as usize == 1);
    assert!(bindings::lunar_topology_layout_LUNAR_TOPO_RD_OVERUTILIZED_SIZE as usize == 1);
};

/// The scheduling domains of `cpu`, from the lowest level up, as C `for_each_domain(cpu, sd)`.
///
/// The domains are those published when the walk starts; a concurrent rebuild publishes a new
/// set and frees this one only after an RCU grace period, so the borrows last as long as the
/// guard. A CPU outside every domain (offline, or isolated) yields nothing.
///
/// ```ignore
/// use lunar::prelude::*;
/// use lunar::{cpu::PossibleCpu, sched, sync::rcu};
///
/// fn llc_weight(cpu: PossibleCpu) -> u32 {
///     let guard = rcu::read_lock();
///     sched::domains(cpu, &guard)
///         .find(|sd| sd.flags().contains(sched::DomainFlags::SHARE_LLC))
///         .map_or(1, |sd| sd.span().weight())
/// }
/// ```
///
/// The matching C:
///
/// ```c
/// rcu_read_lock();
/// for_each_domain(cpu, sd) {
///         if (sd->flags & SD_SHARE_LLC) {
///                 weight = cpumask_weight(sched_domain_span(sd));
///                 break;
///         }
/// }
/// rcu_read_unlock();
/// ```
pub fn domains<'g>(cpu: PossibleCpu, _rcu: &'g rcu::Guard) -> impl Iterator<Item = &'g Domain> {
    // SAFETY: a possible CPU has a runqueue, which `cpu_rq()` returns.
    let rq = unsafe { bindings::sched_rq(cpu.id() as i32) };
    // SAFETY: runqueues live as long as the kernel; `rq->sd` is a naturally aligned pointer
    // (size asserted above). One READ_ONCE, as the `rcu_dereference()` in `for_each_domain()`.
    let sd = unsafe { read_once::read_word::<RQ_SD>(rq.cast()) };
    Domains {
        next: sd as *const Domain,
        _rcu: PhantomData,
    }
}

struct Domains<'g> {
    next: *const Domain,
    _rcu: PhantomData<&'g rcu::Guard>,
}

impl<'g> Iterator for Domains<'g> {
    type Item = &'g Domain;

    #[inline]
    fn next(&mut self) -> Option<&'g Domain> {
        if self.next.is_null() {
            return None;
        }
        // SAFETY: the pointer came from `rq->sd` or a `parent` link read under the RCU read
        // lock held for 'g. Domains are freed with `call_rcu()` (`destroy_sched_domains()`,
        // which frees the whole parent chain), so the domain outlives 'g.
        let sd = unsafe { &*self.next };
        self.next = sd.parent();
        Some(sd)
    }
}

/// A scheduling domain (`struct sched_domain`), as [`domains`] borrows it.
#[repr(transparent)]
pub struct Domain(Opaque<bindings::sched_domain>);

impl Domain {
    #[inline]
    fn parent(&self) -> *const Domain {
        // SAFETY: the borrow keeps the domain allocated. `parent` is set before the domain is
        // published and not changed afterwards; C `for_each_domain()` reads it plainly too.
        unsafe { (*self.0.get()).parent }.cast()
    }

    /// The CPUs of this domain, as C `sched_domain_span(sd)`.
    ///
    /// ```ignore
    /// let weight = sd.span().weight(); // cpumask_weight(sched_domain_span(sd))
    /// ```
    #[inline]
    pub fn span(&self) -> &Cpumask {
        // SAFETY: `span` is the trailing `unsigned long` array that `to_cpumask()` casts to a
        // cpumask; it is filled before the domain is published and not changed afterwards.
        unsafe { Cpumask::as_ref(addr_of!((*self.0.get()).span).cast()) }
    }

    /// The `SD_*` flags of this domain (`sd->flags`).
    ///
    /// ```ignore
    /// if sd.flags().contains(DomainFlags::ASYM_CPUCAPACITY) {} // sd->flags & SD_ASYM_CPUCAPACITY
    /// ```
    #[inline]
    pub fn flags(&self) -> DomainFlags {
        // SAFETY: the borrow keeps the domain allocated. The topology code sets `flags` while it
        // builds the domains, before it publishes them.
        DomainFlags(unsafe { (*self.0.get()).flags } as u32)
    }

    /// The topology level of this domain (`sd->level`), 0 for the lowest.
    #[inline]
    pub fn level(&self) -> u32 {
        // SAFETY: the borrow keeps the domain allocated; `level` is set before publication.
        unsafe { (*self.0.get()).level as u32 }
    }
}

/// The `SD_*` flags of a [`Domain`].
///
/// Only the flags that both 6.12 and 6.18 have are named (6.18 dropped `SD_OVERLAP`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DomainFlags(u32);

impl DomainFlags {
    /// `SD_BALANCE_NEWIDLE`: balance when about to become idle.
    pub const BALANCE_NEWIDLE: Self = Self(bindings::SD_BALANCE_NEWIDLE as u32);
    /// `SD_BALANCE_EXEC`: balance on exec.
    pub const BALANCE_EXEC: Self = Self(bindings::SD_BALANCE_EXEC as u32);
    /// `SD_BALANCE_FORK`: balance on fork and clone.
    pub const BALANCE_FORK: Self = Self(bindings::SD_BALANCE_FORK as u32);
    /// `SD_BALANCE_WAKE`: balance on wakeup.
    pub const BALANCE_WAKE: Self = Self(bindings::SD_BALANCE_WAKE as u32);
    /// `SD_WAKE_AFFINE`: consider waking on the waking CPU.
    pub const WAKE_AFFINE: Self = Self(bindings::SD_WAKE_AFFINE as u32);
    /// `SD_ASYM_CPUCAPACITY`: the domain has CPUs of different capacities.
    pub const ASYM_CPUCAPACITY: Self = Self(bindings::SD_ASYM_CPUCAPACITY as u32);
    /// `SD_ASYM_CPUCAPACITY_FULL`: the domain has every CPU capacity of the system.
    pub const ASYM_CPUCAPACITY_FULL: Self = Self(bindings::SD_ASYM_CPUCAPACITY_FULL as u32);
    /// `SD_SHARE_CPUCAPACITY`: the CPUs are SMT siblings.
    pub const SHARE_CPUCAPACITY: Self = Self(bindings::SD_SHARE_CPUCAPACITY as u32);
    /// `SD_CLUSTER`: the CPUs share cluster resources.
    pub const CLUSTER: Self = Self(bindings::SD_CLUSTER as u32);
    /// `SD_SHARE_LLC`: the CPUs share the last-level cache.
    pub const SHARE_LLC: Self = Self(bindings::SD_SHARE_LLC as u32);
    /// `SD_SERIALIZE`: only one load balance of this domain at a time.
    pub const SERIALIZE: Self = Self(bindings::SD_SERIALIZE as u32);
    /// `SD_ASYM_PACKING`: prefer the CPUs of higher priority.
    pub const ASYM_PACKING: Self = Self(bindings::SD_ASYM_PACKING as u32);
    /// `SD_PREFER_SIBLING`: spread tasks to the sibling domains.
    pub const PREFER_SIBLING: Self = Self(bindings::SD_PREFER_SIBLING as u32);
    /// `SD_NUMA`: a NUMA level.
    pub const NUMA: Self = Self(bindings::SD_NUMA as u32);

    /// Whether every flag of `other` is set, as C `(sd->flags & other) == other`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The flag bits as C has them in `sd->flags`.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }
}

/// A root domain (`struct root_domain`): the CPUs that balance with each other, and the
/// overload state shared by their runqueues.
#[repr(transparent)]
pub struct RootDomain(Opaque<bindings::root_domain>);

impl RootDomain {
    #[inline]
    fn base(&self) -> *const u8 {
        self.0.get().cast_const().cast()
    }

    /// Whether some CPU of the domain has more than one runnable task, as C
    /// `READ_ONCE(rd->overloaded)` (`get_rd_overloaded()`).
    ///
    /// A snapshot: the load balancer and the enqueue path change it without a common lock.
    #[inline]
    pub fn overloaded(&self) -> bool {
        // SAFETY: the borrow keeps the root domain allocated; `overloaded` is a `bool`
        // (size asserted above). One READ_ONCE, as C.
        unsafe { read_once::read_u8::<RD_OVERLOADED>(self.base()) != 0 }
    }

    /// Whether some CPU of the domain is overutilized, as C `READ_ONCE(rd->overutilized)`.
    ///
    /// This is the raw flag. C `is_rd_overutilized()` also returns true while energy-aware
    /// scheduling is off. A snapshot, as [`RootDomain::overloaded`].
    #[inline]
    pub fn overutilized(&self) -> bool {
        // SAFETY: as in `overloaded()`.
        unsafe { read_once::read_u8::<RD_OVERUTILIZED>(self.base()) != 0 }
    }

    /// The CPUs attached to the root domain (`rd->span`).
    ///
    /// A CPU joins or leaves the span under its own runqueue lock, so the bits of other CPUs may
    /// change while it is borrowed; C reads it the same way.
    #[inline]
    pub fn span(&self) -> &Cpumask {
        // SAFETY: the borrow keeps the root domain allocated; `span` is a `cpumask_var_t` (size
        // asserted above) allocated with the root domain and freed with it. Its bits change only
        // through the atomic cpumask bit operations.
        unsafe { &*CpumaskVar::from_raw(self.base().add(RD_SPAN).cast()) }
    }
}

impl RqLocked {
    /// The root domain of this runqueue (`rq->rd`).
    ///
    /// ```ignore
    /// let rq = Rq::of(cpu).lock();
    /// if rq.rd().overloaded() {} // READ_ONCE(rq->rd->overloaded)
    /// ```
    #[inline]
    pub fn rd(&self) -> &RootDomain {
        // SAFETY: the borrow proves that this runqueue's lock is held. `rq_attach_root()` (the
        // only writer of `rq->rd` after boot) swaps it under the same lock, so this plain read
        // does not race. The runqueue's reference (counted in `rd->refcount`) keeps the root
        // domain alive while `rq->rd` points to it; `rq_attach_root()` drops that reference
        // under the lock and frees the old root domain with `call_rcu()` only after unlocking,
        // so the root domain outlives the borrow of the lock proof. `sched_init()` attaches
        // every runqueue to `def_root_domain`, so the pointer is never NULL.
        unsafe {
            let rd = self
                .as_ptr()
                .cast::<u8>()
                .add(RQ_RD)
                .cast::<*mut bindings::root_domain>()
                .read();
            &*rd.cast::<RootDomain>()
        }
    }
}

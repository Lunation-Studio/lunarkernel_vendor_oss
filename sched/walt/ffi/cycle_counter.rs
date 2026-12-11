// SPDX-License-Identifier: GPL-2.0-only

//! The cycle counter drivers' register maps, counters, devices and device tree nodes, and the C
//! entry points.

use core::ffi::CStr;
use core::marker::PhantomData;
use core::ptr::{
    addr_of,
    addr_of_mut,
    null_mut, //
};
use core::sync::atomic::{
    AtomicBool,
    AtomicPtr,
    AtomicU32,
    AtomicU64,
    Ordering::Relaxed, //
};
use lunar::bindings::{
    self,
    device_node,
    platform_device,
    resource, //
};
use lunar::c_owned::{
    SpinIrqGuard,
    SpinLock, //
};
use lunar::cpu::PossibleCpu;
use lunar::ffi::{
    c_int,
    c_void, //
};
use lunar::raw::Opaque;

use super::generated as c;
use super::possible_cpus;

pub(crate) use c::walt_cpufreq_soc_data as SocData;

pub(crate) const EINVAL: i32 = bindings::EINVAL as i32;
pub(crate) const ENODEV: i32 = bindings::ENODEV as i32;
pub(crate) const ENOMEM: i32 = bindings::ENOMEM as i32;
pub(crate) const EBUSY: i32 = bindings::EBUSY as i32;

pub(crate) const MAX_CLUSTERS: usize = c::MAX_CLUSTERS as usize;

const NR_CPUS: usize = bindings::CONFIG_NR_CPUS as usize;

/// A `spinlock_t` in Rust storage, zeroed until it is initialized.
struct Lock(Opaque<bindings::spinlock>);

// SAFETY: A kernel spinlock is made to be taken from several CPUs; Rust reaches it only through
// SpinLock.
unsafe impl Sync for Lock {}

impl Lock {
    const fn new() -> Self {
        Self(Opaque::uninit())
    }

    fn get(&self) -> &SpinLock {
        // SAFETY: The lock is static storage that never moves. It is taken only through the
        // published tokens, which exist after publish_*() initialized it.
        unsafe { SpinLock::from_raw(self.0.get()) }
    }

    /// C `spin_lock_init()`.
    ///
    /// # Safety
    /// Nobody holds or can take the lock: its counter is not published.
    unsafe fn init(&self, name: &'static CStr) {
        // SAFETY: The caller has the lock to itself; name and key are static.
        unsafe { self.get().init(name, lunar::sync::static_lock_class!()) };
    }
}

/// A per-CPU counter of the cpufreq hardware (C `struct cpufreq_counter`).
pub(crate) struct CpuCounter {
    total: AtomicU64,
    prev: AtomicU32,
    lock: Lock,
}

impl CpuCounter {
    const fn new() -> Self {
        Self {
            total: AtomicU64::new(0),
            prev: AtomicU32::new(0),
            lock: Lock::new(),
        }
    }

    /// Takes the counter's lock with interrupts saved and disabled.
    pub(crate) fn lock(&self) -> CpuLocked<'_> {
        CpuLocked {
            counter: self,
            _guard: self.lock.get().lock_irqsave(),
        }
    }
}

/// A [`CpuCounter`] under its lock.
pub(crate) struct CpuLocked<'a> {
    counter: &'a CpuCounter,
    _guard: SpinIrqGuard<'a>,
}

impl CpuLocked<'_> {
    /// The register value of the last read.
    pub(crate) fn prev(&self) -> u32 {
        self.counter.prev.load(Relaxed)
    }

    /// Adds `delta` to the total, records `value` as the last read and returns the total.
    pub(crate) fn advance(&self, delta: u64, value: u32) -> u64 {
        let total = self.counter.total.load(Relaxed).wrapping_add(delta);
        self.counter.total.store(total, Relaxed);
        self.counter.prev.store(value, Relaxed);
        total
    }
}

/// A per-cluster gclk counter (C `struct gclk_counter`).
pub(crate) struct ClusterCounter {
    total: AtomicU64,
    prev: AtomicU64,
    lock: Lock,
}

impl ClusterCounter {
    const fn new() -> Self {
        Self {
            total: AtomicU64::new(0),
            prev: AtomicU64::new(0),
            lock: Lock::new(),
        }
    }

    /// Takes the counter's lock with interrupts saved and disabled.
    pub(crate) fn lock(&self) -> ClusterLocked<'_> {
        ClusterLocked {
            counter: self,
            _guard: self.lock.get().lock_irqsave(),
        }
    }
}

/// A [`ClusterCounter`] under its lock.
pub(crate) struct ClusterLocked<'a> {
    counter: &'a ClusterCounter,
    _guard: SpinIrqGuard<'a>,
}

impl ClusterLocked<'_> {
    /// The register value of the last read.
    pub(crate) fn prev(&self) -> u64 {
        self.counter.prev.load(Relaxed)
    }

    /// Adds `delta` to the total, records `value` as the last read and returns the total.
    pub(crate) fn advance(&self, delta: u64, value: u64) -> u64 {
        let total = self.counter.total.load(Relaxed).wrapping_add(delta);
        self.counter.total.store(total, Relaxed);
        self.counter.prev.store(value, Relaxed);
        total
    }
}

/// Proof that the cpufreq counter is published, so that its per-CPU locks are initialized.
pub(crate) struct CpufreqPublished(());

impl CpufreqPublished {
    pub(crate) fn counter(&self, cpu: PossibleCpu) -> Option<&'static CpuCounter> {
        CPU_COUNTERS.get(cpu.id() as usize)
    }
}

/// Proof that the gclk counter is published, so that its per-cluster locks are initialized.
pub(crate) struct GclkPublished(());

impl GclkPublished {
    pub(crate) fn counter(&self, index: i32) -> Option<&'static ClusterCounter> {
        CLUSTER_COUNTERS.get(usize::try_from(index).ok()?)
    }
}

/// The mapped registers of a cpufreq domain (C `struct walt_cpufreq_data`).
struct DomainSlot {
    base: AtomicPtr<c_void>,
    soc: AtomicPtr<SocData>,
}

impl DomainSlot {
    const fn new() -> Self {
        Self {
            base: AtomicPtr::new(null_mut()),
            soc: AtomicPtr::new(null_mut()),
        }
    }
}

/// The published registers of a cpufreq domain.
pub(crate) struct Domain {
    base: *mut c_void,
    soc: &'static SocData,
}

impl Domain {
    pub(crate) fn soc(&self) -> &'static SocData {
        self.soc
    }

    /// C `readl_relaxed(base + soc_data->reg_cycle_cntr + offset)`.
    pub(crate) fn read_cycles(&self, offset: u16) -> u32 {
        let address = self
            .base
            .cast::<u8>()
            .wrapping_add(self.soc.reg_cycle_cntr as usize)
            .wrapping_add(usize::from(offset));
        // SAFETY: As in the C, the probe mapped the domain's registers, which hold the counter
        // of each core at the offsets that its SoC data describes, and keeps them mapped.
        unsafe { c::walt_cycle_counter_readl(address.cast()) }
    }
}

/// The published registers of a gclk cluster counter.
pub(crate) struct ClusterBase(*mut c_void);

impl ClusterBase {
    /// C `readq_relaxed(base)`.
    pub(crate) fn read(&self) -> u64 {
        // SAFETY: The probe mapped the cluster's counter at the start of the region and keeps it
        // mapped, as in the C.
        unsafe { c::walt_cycle_counter_readq(self.0) }
    }
}

/// Registers that a device's probe mapped with `devm_ioremap()`.
pub(crate) struct Base(*mut c_void);

impl Base {
    /// Whether the hardware is enabled: bit 0 of the enable register.
    pub(crate) fn enabled(&self, soc: &SocData) -> bool {
        enabled(self.0, soc)
    }
}

/// Registers mapped with `of_iomap()`, unmapped unless they are kept.
pub(crate) struct Mapping(*mut c_void);

impl Mapping {
    /// Whether the hardware is enabled: bit 0 of the enable register.
    pub(crate) fn enabled(&self, soc: &SocData) -> bool {
        enabled(self.0, soc)
    }

    /// C `iounmap()`.
    pub(crate) fn unmap(self) {
        // SAFETY: The mapping came from of_iomap() and nothing kept it.
        unsafe { c::walt_cycle_counter_iounmap(self.0) };
    }

    /// Keeps the mapping for good.
    pub(crate) fn keep(self) -> Base {
        Base(self.0)
    }
}

/// A WALT cluster on `cluster_head`.
pub(crate) struct Cluster(*mut c::walt_sched_cluster);

impl Cluster {
    /// C `cluster->id`.
    pub(crate) fn id(&self) -> i32 {
        // SAFETY: Clusters are built before the cycle counter and never freed.
        unsafe { addr_of!((*self.0).id).read() }
    }

    /// C `cluster_first_cpu()`: the raw CPU number, for the device tree lookups.
    pub(crate) fn first_cpu(&self) -> i32 {
        // SAFETY: Clusters are built before the cycle counter and never freed.
        unsafe { c::walt_cycle_counter_first_cpu(self.0) }
    }

    /// C `cluster_first_cpu()` as a possible CPU; WALT builds clusters from possible CPUs.
    pub(crate) fn first_possible(&self) -> Option<PossibleCpu> {
        PossibleCpu::new(u32::try_from(self.first_cpu()).ok()?)
    }
}

/// A device tree node that holds a reference.
pub(crate) struct Node(*mut device_node);

impl Node {
    /// C `of_device_is_compatible()`.
    pub(crate) fn compatible(&self, compat: &CStr) -> bool {
        // SAFETY: The node holds a reference; the string is terminated.
        unsafe { c::walt_cycle_counter_compatible(self.0, compat.as_ptr().cast()) }
    }

    /// C `of_iomap(np, index)`.
    pub(crate) fn iomap(&self, index: u32) -> Option<Mapping> {
        // SAFETY: The node holds a reference.
        let base = unsafe { c::walt_cycle_counter_of_iomap(self.0, index as i32) };
        (!base.is_null()).then_some(Mapping(base))
    }

    /// C `of_node_put()`.
    pub(crate) fn put(self) {
        // SAFETY: This drops the reference that the node holds.
        unsafe { c::walt_cycle_counter_node_put(self.0) };
    }
}

/// A memory resource of a device being probed.
pub(crate) struct Resource<'a>(*mut resource, PhantomData<&'a ()>);

/// The platform device of a running probe.
pub(crate) struct Device<'a>(*mut platform_device, PhantomData<&'a ()>);

impl<'a> Device<'a> {
    /// C `platform_get_resource(pdev, IORESOURCE_MEM, index)`.
    pub(crate) fn mem(&self, index: u32) -> Option<Resource<'a>> {
        // SAFETY: The probe holds the device.
        let res = unsafe { c::walt_cycle_counter_mem(self.0, index) };
        (!res.is_null()).then_some(Resource(res, PhantomData))
    }

    /// C `devm_request_mem_region()` of the whole resource.
    pub(crate) fn request(&self, res: &Resource<'a>) -> bool {
        // SAFETY: The probe holds the device, which owns the resource.
        unsafe { c::walt_cycle_counter_request(self.0, res.0) }
    }

    /// C `devm_ioremap()` of the whole resource.
    pub(crate) fn ioremap(&self, res: &Resource<'a>) -> Option<Base> {
        // SAFETY: The probe holds the device, which owns the resource.
        let base = unsafe { c::walt_cycle_counter_ioremap(self.0, res.0) };
        (!base.is_null()).then_some(Base(base))
    }

    /// C `of_device_get_match_data()`.
    pub(crate) fn match_data(&self) -> Option<&'static SocData> {
        // SAFETY: The probe holds the device. Each entry of the cpufreq driver's match table
        // that has data points at HW or EPSS, which are permanent.
        unsafe { c::walt_cycle_counter_match_data(self.0).as_ref() }
    }

    pub(crate) fn mem_error(&self, index: i32) {
        // SAFETY: The probe holds the device; the format takes a scalar.
        unsafe { c::walt_cycle_counter_mem_error(self.0, index) };
    }

    pub(crate) fn request_error(&self, res: &Resource<'a>) {
        // SAFETY: The probe holds the device, which owns the resource.
        unsafe { c::walt_cycle_counter_request_error(self.0, res.0) };
    }

    pub(crate) fn map_error(&self, res: &Resource<'a>) {
        // SAFETY: The probe holds the device, which owns the resource.
        unsafe { c::walt_cycle_counter_map_error(self.0, res.0) };
    }

    pub(crate) fn domain_error(&self, index: i32) {
        // SAFETY: The probe holds the device; the format takes a scalar.
        unsafe { c::walt_cycle_counter_domain_error(self.0, index) };
    }
}

/// The one right to initialize a hardware counter's locks and publish it.
pub(crate) struct Claim(());

/// The cpufreq hardware of the OSM generation (C `hw_soc_data`).
pub(crate) static HW: &SocData = &walt_cpufreq_hw_soc_data;

/// The cpufreq hardware of the EPSS generation (C `epss_soc_data`).
pub(crate) static EPSS: &SocData = &walt_cpufreq_epss_soc_data;

static CPU_COUNTERS: [CpuCounter; NR_CPUS] = [const { CpuCounter::new() }; NR_CPUS];

static CLUSTER_COUNTERS: [ClusterCounter; MAX_CLUSTERS] =
    [const { ClusterCounter::new() }; MAX_CLUSTERS];

static DOMAINS: [DomainSlot; MAX_CLUSTERS] = [const { DomainSlot::new() }; MAX_CLUSTERS];

static CLUSTER_BASES: [AtomicPtr<c_void>; MAX_CLUSTERS] =
    [const { AtomicPtr::new(null_mut()) }; MAX_CLUSTERS];

#[no_mangle]
static walt_cpufreq_hw_soc_data: SocData = SocData {
    reg_enable: 0x0,
    reg_cycle_cntr: 0x9c0,
    accumulative_counter: false,
};

#[no_mangle]
static walt_cpufreq_epss_soc_data: SocData = SocData {
    reg_enable: 0x0,
    reg_cycle_cntr: 0x3c4,
    accumulative_counter: true,
};

/// Set by the first publication, so that a counter's locks are initialized at most once and
/// never while a published counter can hold them.
static CLAIMED: AtomicBool = AtomicBool::new(false);

fn enabled(base: *mut c_void, soc: &SocData) -> bool {
    let address = base.cast::<u8>().wrapping_add(soc.reg_enable as usize);
    // SAFETY: The caller's mapping covers the enable register that its SoC data names.
    unsafe { c::walt_cycle_counter_readl(address.cast()) & 0x1 != 0 }
}

/// The index of a cluster's slot, `None` from `MAX_CLUSTERS` on.
pub(crate) fn cluster_index(id: i32) -> Option<usize> {
    usize::try_from(id).ok().filter(|&id| id < MAX_CLUSTERS)
}

/// The clusters in `cluster_head` order (C `for_each_sched_cluster()`).
pub(crate) fn clusters() -> impl Iterator<Item = Cluster> {
    // SAFETY: WALT builds the cluster list before the cycle counter and never changes it after.
    let first = unsafe { c::walt_cycle_counter_next_cluster(null_mut()) };
    core::iter::successors((!first.is_null()).then_some(Cluster(first)), |cluster| {
        // SAFETY: As above; the cluster is on the list.
        let next = unsafe { c::walt_cycle_counter_next_cluster(cluster.0) };
        (!next.is_null()).then_some(Cluster(next))
    })
}

/// C `cpu_cluster(cpu)->id`.
pub(crate) fn cpu_cluster(cpu: PossibleCpu) -> i32 {
    // SAFETY: A possible CPU indexes the per-CPU cluster pointers, which WALT set for every
    // possible CPU before it registered the cycle counter drivers.
    unsafe { c::walt_cycle_counter_cpu_cluster(cpu.id() as c_int) }
}

/// C `topology_core_id()`.
pub(crate) fn core_id(cpu: PossibleCpu) -> i32 {
    // SAFETY: A possible CPU indexes the CPU topology array.
    unsafe { c::walt_cycle_counter_core_id(cpu.id() as c_int) }
}

/// C `topology_cluster_id()`.
pub(crate) fn cluster_id(cpu: PossibleCpu) -> i32 {
    // SAFETY: A possible CPU indexes the CPU topology array.
    unsafe { c::walt_cycle_counter_cluster_id(cpu.id() as c_int) }
}

/// The node and first cell of `cpu`'s `qcom,freq-domain` phandle, or the C error.
pub(crate) fn freq_domain(cpu: i32) -> Result<(Node, u32), i32> {
    let mut np = null_mut();
    let mut index = 0;
    // SAFETY: The outputs are locals.
    let ret = unsafe { c::walt_cycle_counter_freq_domain(cpu, &mut np, &mut index) };
    if ret != 0 {
        return Err(ret);
    }
    Ok((Node(np), index))
}

/// C `pr_err()` that `cpu`'s cpufreq hardware is not enabled.
pub(crate) fn cpu_error(cpu: i32) {
    // SAFETY: The format takes a scalar.
    unsafe { c::walt_cycle_counter_cpu_error(cpu) };
}

/// Stores a cpufreq domain (C `cpufreq_data[id]`).
pub(crate) fn set_domain(id: usize, soc: Option<&'static SocData>, base: Option<&Base>) {
    let Some(slot) = DOMAINS.get(id) else {
        return;
    };
    let soc = soc.map_or(null_mut(), |soc| (soc as *const SocData).cast_mut());
    slot.soc.store(soc, Relaxed);
    slot.base
        .store(base.map_or(null_mut(), |base| base.0), Relaxed);
}

/// The registers of the cpufreq domain of cluster `id`, if it has both.
pub(crate) fn domain(id: i32) -> Option<Domain> {
    let slot = DOMAINS.get(cluster_index(id)?)?;
    let soc = slot.soc.load(Relaxed);
    // SAFETY: A stored SoC data pointer is HW or EPSS, which are permanent.
    let soc = unsafe { soc.as_ref() }?;
    let base = slot.base.load(Relaxed);
    (!base.is_null()).then_some(Domain { base, soc })
}

/// Stores a gclk cluster counter (C `ncc_data[index].base`).
pub(crate) fn set_cluster_base(index: usize, base: Base) {
    if let Some(slot) = CLUSTER_BASES.get(index) {
        slot.store(base.0, Relaxed);
    }
}

/// The registers of the gclk counter of cluster `index`.
pub(crate) fn cluster_base(index: i32) -> Option<ClusterBase> {
    let base = CLUSTER_BASES.get(cluster_index(index)?)?.load(Relaxed);
    (!base.is_null()).then_some(ClusterBase(base))
}

/// The callback slot that WALT reads on every cycle sample (C `walt_get_cycle_counts_cb`).
fn callback() -> &'static AtomicPtr<c_void> {
    // SAFETY: The slot is permanent, pointer-sized C storage (a nullable function pointer).
    // C reads it with plain loads and this file writes it once, with a relaxed atomic store,
    // as the plain C store did.
    unsafe { AtomicPtr::from_ptr(addr_of_mut!(c::walt_get_cycle_counts_cb).cast()) }
}

/// Whether a cycle counter is published (C `walt_get_cycle_counts_cb != NULL`).
pub(crate) fn published() -> bool {
    !callback().load(Relaxed).is_null()
}

/// Claims the publication: `None` once any cycle counter is published or claimed (C
/// `if (!walt_get_cycle_counts_cb)`). At most one `Claim` exists per boot.
pub(crate) fn claim() -> Option<Claim> {
    (!published() && !CLAIMED.swap(true, Relaxed)).then_some(Claim(()))
}

/// Initializes the per-CPU locks, then publishes the cpufreq counter.
pub(crate) fn publish_cpufreq(claim: Claim) {
    let Claim(()) = claim;
    for cpu in possible_cpus() {
        if let Some(counter) = CPU_COUNTERS.get(cpu.id() as usize) {
            // SAFETY: The only claim is consumed here, before the counter is published, so
            // nobody holds or takes its lock.
            unsafe { counter.lock.init(c"&walt_cpufreq_counter[cpu].lock") };
        }
    }
    publish(walt_cpufreq_get_cpu_cycle_counter);
}

/// Initializes the per-cluster locks, then publishes the gclk counter.
pub(crate) fn publish_gclk(claim: Claim) {
    let Claim(()) = claim;
    for counter in &CLUSTER_COUNTERS {
        // SAFETY: As in `publish_cpufreq`.
        unsafe { counter.lock.init(c"&walt_gclk_counter[i].lock") };
    }
    publish(walt_get_ncc_gclk_cycle_counter);
}

fn publish(counter: unsafe extern "C" fn(c_int, u64) -> u64) {
    callback().store(counter as *mut c_void, Relaxed);
    // SAFETY: Probes and initialization publish from process context, after the counter's
    // locks are initialized, as the C did; C reads the flag with plain loads.
    unsafe {
        AtomicBool::from_ptr(addr_of_mut!(c::use_cycle_counter)).store(true, Relaxed);
        bindings::complete(addr_of_mut!(c::walt_get_cycle_counts_cb_completion));
    }
}

/// The cpufreq hardware's cycles of `cpu` (C `walt_cpufreq_get_cpu_cycle_counter()`).
///
/// # Safety
/// Only WALT's cycle counter callback calls this, after `publish_cpufreq()`.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cpufreq_get_cpu_cycle_counter(cpu: c_int, wc: u64) -> u64 {
    let _ = wc;
    // WALT passes its CPUs; anything else reads 0 instead of indexing past the arrays.
    let Some(cpu) = u32::try_from(cpu).ok().and_then(PossibleCpu::new) else {
        return 0;
    };
    crate::cycle_counter::cpufreq_read(&CpufreqPublished(()), cpu)
}

/// The gclk cycles of `cpu`'s cluster (C `walt_get_ncc_gclk_cycle_counter()`).
///
/// # Safety
/// Only WALT's cycle counter callback calls this, after `publish_gclk()`.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_get_ncc_gclk_cycle_counter(cpu: c_int, wc: u64) -> u64 {
    let _ = wc;
    // As in `walt_cpufreq_get_cpu_cycle_counter`.
    let Some(cpu) = u32::try_from(cpu).ok().and_then(PossibleCpu::new) else {
        return 0;
    };
    crate::cycle_counter::gclk_read(&GclkPublished(()), cpu)
}

/// Registers the cpufreq cycle counter driver.
///
/// # Safety
/// Only WALT's initialization calls this, once.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cpufreq_cycle_cntr_driver_register() -> c_int {
    // SAFETY: The driver and its table are static storage of the helper, registered once.
    unsafe { c::walt_cpufreq_cycle_counter_register() }
}

/// Registers the gclk cycle counter driver.
///
/// # Safety
/// Only WALT's initialization calls this, once.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_gclk_cycle_counter_driver_register() -> c_int {
    // SAFETY: The driver and its table are static storage of the helper, registered once.
    unsafe { c::walt_gclk_cycle_counter_register() }
}

/// Maps the cpufreq counters through the CPUs' cpufreq hardware nodes.
///
/// # Safety
/// Only WALT's initialization calls this, from process context.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_cpufreq_cycle_cntr_from_cpufreq_node() -> c_int {
    crate::cycle_counter::from_cpufreq_node()
}

#[lunar::c_fn(walt_cpufreq_cycle_cntr_driver_probe)]
fn walt_cpufreq_cycle_cntr_driver_probe_rust(pdev: *mut platform_device) -> c_int {
    crate::cycle_counter::cpufreq_probe(&Device(pdev, PhantomData))
}

#[lunar::c_fn(walt_gclk_cycle_counter_driver_probe)]
fn walt_gclk_cycle_counter_driver_probe_rust(pdev: *mut platform_device) -> c_int {
    crate::cycle_counter::gclk_probe(&Device(pdev, PhantomData))
}

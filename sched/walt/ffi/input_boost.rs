// SPDX-License-Identifier: GPL-2.0-only

//! Input boost's work items, per-CPU frequency requests, cpufreq policies and C entry points.

use core::mem::MaybeUninit;
use core::ptr::{
    addr_of_mut,
    NonNull, //
};
use core::sync::atomic::{
    AtomicU32,
    Ordering::Relaxed, //
};
use lunar::bindings::{
    self,
    wq_flags_WQ_HIGHPRI, //
};
use lunar::cpu::{
    PerCpuValue,
    PossibleCpu, //
};
use lunar::cpumask::Cpumask;
use lunar::ffi::c_int;
use lunar::raw::Opaque;
use lunar::workqueue::{
    Queue,
    QueueSlot, //
};

use super::generated;

pub(crate) use super::possible_cpus;

pub(crate) const EFAULT: i32 = bindings::EFAULT as i32;
pub(crate) const ESRCH: i32 = bindings::ESRCH as i32;

#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
const NR_CPUS: usize = generated::WALT_NR_CPUS as usize;

struct Work<T>(Opaque<T>);

// SAFETY: Initialization runs once before anything queues the items; afterwards only the
// workqueue API, which serializes itself, touches them.
unsafe impl<T> Sync for Work<T> {}

struct Request(MaybeUninit<generated::freq_qos_request>);

// SAFETY: Only a stable per-CPU address is exposed; initialization adds each request once
// before the work that updates it can run, and the kernel synchronizes the constraint lists.
unsafe impl Send for Request {}

/// A counted cpufreq policy (C `cpufreq_cpu_get()`), put on drop.
pub(crate) struct Policy(NonNull<bindings::cpufreq_policy>);

impl Policy {
    pub(crate) fn get(cpu: u32) -> Option<Self> {
        // SAFETY: cpufreq_cpu_get checks the CPU and takes a reference on a policy it returns.
        NonNull::new(unsafe { generated::cpufreq_cpu_get(cpu) }.cast()).map(Self)
    }

    pub(crate) fn cpu(&self) -> PossibleCpu {
        // SAFETY: The reference keeps the policy allocated; its CPU field is read as in C.
        let cpu = unsafe { generated::walt_input_boost_policy_cpu(self.0.as_ptr()) };
        // SAFETY: The managing CPU of a policy is one of its related, possible CPUs.
        unsafe { PossibleCpu::new_unchecked(cpu) }
    }

    /// Adds `cpu`'s minimum-frequency request at the policy's current minimum. Like the C,
    /// which never puts it, the policy reference is kept.
    pub(crate) fn add_request(self, cpu: PossibleCpu) -> i32 {
        // SAFETY: The reference keeps the policy and its constraints alive; the request slot is
        // the CPU's permanent per-CPU storage, added once by initialization.
        let ret = unsafe {
            generated::walt_input_boost_add_request(
                self.0.as_ptr(),
                addr_of_mut!((*QOS_REQ.slot(cpu.offset())).0).cast(),
            )
        };
        core::mem::forget(self);
        ret
    }

    pub(crate) fn debug_before(&self, ib_min: u32) {
        #[cfg(CONFIG_DYNAMIC_DEBUG)]
        // SAFETY: The reference keeps the policy allocated for the scalar reads of the print.
        unsafe {
            generated::walt_input_boost_debug_before(self.0.as_ptr(), ib_min)
        };
        let _ = ib_min;
    }

    pub(crate) fn debug_after(&self) {
        #[cfg(CONFIG_DYNAMIC_DEBUG)]
        // SAFETY: The reference keeps the policy allocated for the scalar reads of the print.
        unsafe {
            generated::walt_input_boost_debug_after(self.0.as_ptr())
        };
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        // SAFETY: This releases the reference that get took.
        unsafe { generated::cpufreq_cpu_put(self.0.as_ptr()) };
    }
}

/// The CPU hotplug read lock (C `cpus_read_lock()`), released on drop.
pub(crate) struct HotplugRead(());

impl HotplugRead {
    pub(crate) fn lock() -> Self {
        // SAFETY: The work items call this in process context without holding the lock.
        unsafe { generated::cpus_read_lock() };
        Self(())
    }
}

impl Drop for HotplugRead {
    fn drop(&mut self) {
        // SAFETY: lock took the read lock on this task.
        unsafe { generated::cpus_read_unlock() };
    }
}

/// A copy of the online mask on the stack, as the C `struct cpumask` local.
pub(crate) struct OnlineMask(Cpumask);

impl OnlineMask {
    pub(crate) fn new(_hotplug: &HotplugRead) -> Self {
        let mask = Cpumask::new_zero();
        // SAFETY: The destination is a whole, exclusively owned cpumask.
        unsafe { generated::walt_input_boost_copy_online(mask.as_raw().cast()) };
        Self(mask)
    }

    /// The first CPU from `cpu` on, as each step of C `for_each_cpu()` finds it.
    pub(crate) fn next(&self, cpu: u32) -> Option<u32> {
        // SAFETY: The mask is a whole cpumask that this object owns.
        let next = unsafe { generated::walt_input_boost_next_cpu(cpu, self.0.as_raw().cast()) };
        u32::try_from(next).ok()
    }

    /// Removes the policy's related CPUs (C `cpumask_andnot()`).
    pub(crate) fn drop_related(&mut self, policy: &Policy) {
        // SAFETY: The mask is exclusively owned; the reference keeps the related mask alive.
        unsafe {
            generated::walt_input_boost_drop_related(self.0.as_raw().cast(), policy.0.as_ptr())
        };
    }
}

// Without the OEM hooks, input boost owns its sysctl storage; the OEM provider has its own.
#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
#[no_mangle]
#[link_section = ".bss"]
static mut sysctl_input_boost_freq: [u32; NR_CPUS] = [0; NR_CPUS];

#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
#[no_mangle]
#[link_section = ".bss"]
static mut sysctl_sched_boost_on_input: u32 = 0;

#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
#[no_mangle]
#[link_section = ".data"]
static mut sysctl_input_boost_ms: u32 = 40;

lunar::per_cpu! {
    BOOST_MIN {
        type: AtomicU32,
        init: AtomicU32::new(0),
    },
}

#[link_section = ".data..percpu"]
static QOS_REQ: PerCpuValue<Request> = PerCpuValue::new(Request(MaybeUninit::zeroed()));

static QUEUE: QueueSlot = QueueSlot::new();
static BOOST_WORK: Work<bindings::work_struct> = Work(Opaque::uninit());
static REM_WORK: Work<bindings::delayed_work> = Work(Opaque::uninit());

pub(crate) fn boost_min(cpu: PossibleCpu) -> u32 {
    BOOST_MIN.on(cpu).load(Relaxed)
}

pub(crate) fn set_boost_min(cpu: PossibleCpu, value: u32) {
    BOOST_MIN.on(cpu).store(value, Relaxed);
}

/// Changes `cpu`'s minimum-frequency request (C `freq_qos_update_request()`).
pub(crate) fn update_request(cpu: PossibleCpu, value: u32) -> i32 {
    // SAFETY: Initialization added every possible CPU's request before it registered the
    // input handler, the only source of the work that updates them.
    unsafe {
        let request = addr_of_mut!((*QOS_REQ.slot(cpu.offset())).0).cast();
        generated::freq_qos_update_request(request, value as i32)
    }
}

/// Allocates the queue (C `alloc_workqueue("inputboost_wq", WQ_HIGHPRI, 0)`) and keeps it.
pub(crate) fn alloc_queue() -> bool {
    match Queue::new(c"inputboost_wq", wq_flags_WQ_HIGHPRI, 0) {
        Ok(queue) => QUEUE.publish(queue).is_ok(),
        Err(_) => false,
    }
}

/// Initializes both work items (C `INIT_WORK()` and `INIT_DELAYED_WORK()`).
pub(crate) fn init_work() {
    // SAFETY: Initialization runs once, before anything can queue the static items.
    unsafe { generated::walt_input_boost_init_work(BOOST_WORK.0.get(), REM_WORK.0.get()) };
}

fn queue() -> *mut bindings::workqueue_struct {
    QUEUE
        .get()
        .map_or(core::ptr::null_mut(), |queue| queue.as_ptr().cast())
}

pub(crate) fn queue_boost() {
    // SAFETY: The work item is initialized before the input handler that queues it registers.
    unsafe { generated::walt_input_boost_queue(queue(), BOOST_WORK.0.get()) };
}

pub(crate) fn boost_pending() -> bool {
    // SAFETY: Only the pending bit of the initialized static item is read.
    unsafe { generated::walt_input_boost_pending(BOOST_WORK.0.get()) }
}

pub(crate) fn queue_rem(ms: u32) {
    // SAFETY: The boost work, which calls this, runs only after initialization.
    unsafe { generated::walt_input_boost_queue_rem(queue(), REM_WORK.0.get(), ms) };
}

pub(crate) fn cancel_rem_sync() {
    // SAFETY: The delayed item is initialized, and the boost work never runs inside it.
    unsafe { generated::cancel_delayed_work_sync(REM_WORK.0.get()) };
}

pub(crate) fn sched_set_boost(boost: i32) -> i32 {
    // SAFETY: WALT's boost entry takes a plain value from process context.
    unsafe { generated::sched_set_boost(boost) }
}

/// C `ktime_to_us(ktime_get())`, as the unsigned value that input boost stores.
pub(crate) fn now_us() -> u64 {
    // SAFETY: The monotonic clock can be read in any context except NMI.
    let now = unsafe { generated::ktime_get() };
    (now / 1000) as u64
}

pub(crate) fn report(floor: u32) {
    // SAFETY: The core boost report takes a plain value.
    unsafe { generated::walt_input_boost_report(floor) };
}

pub(crate) fn debug_reset() {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: The print has no arguments.
    unsafe {
        generated::walt_input_boost_debug_reset()
    };
}

pub(crate) fn debug_set() {
    #[cfg(CONFIG_DYNAMIC_DEBUG)]
    // SAFETY: The print has no arguments.
    unsafe {
        generated::walt_input_boost_debug_set()
    };
}

pub(crate) fn update_error(ib_min: u32) {
    // SAFETY: The fixed format takes one scalar.
    unsafe { generated::walt_input_boost_update_error(ib_min) };
}

/// Prints that `cpu` has no policy, under the name of the C function `func`.
pub(crate) fn policy_error(func: &'static core::ffi::CStr, cpu: u32) {
    // SAFETY: The fixed format takes a terminated static string and a scalar.
    unsafe { generated::walt_input_boost_policy_error(func.as_ptr().cast(), cpu as i32) };
}

pub(crate) fn add_error(ret: i32) {
    // SAFETY: The fixed format takes one scalar.
    unsafe { generated::walt_input_boost_add_error(ret) };
}

pub(crate) fn boost_error(enable: bool) {
    // SAFETY: The fixed formats take no arguments.
    unsafe { generated::walt_input_boost_boost_error(enable) };
}

/// The configured boost frequency of `cpu`, 0 past the sysctl table.
#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
pub(crate) fn boost_freq(cpu: PossibleCpu) -> u32 {
    let index = cpu.id() as usize;
    if index >= NR_CPUS {
        return 0;
    }
    // SAFETY: The index is within the permanent table, whose aligned scalars sysctl writes
    // concurrently; a stale sample is fine, as for the C reader.
    unsafe {
        lunar::sync::read_once::read_u32::<0>(
            core::ptr::addr_of!(sysctl_input_boost_freq)
                .cast::<u32>()
                .add(index)
                .cast(),
        )
    }
}

/// The sched_boost type and the duration in milliseconds of a boost.
#[cfg(not(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))]
pub(crate) fn boost_params() -> (u32, u32) {
    // SAFETY: Both are permanent aligned scalars that sysctl writes concurrently; stale
    // samples are fine, as for the C reader.
    unsafe {
        let ty = core::ptr::addr_of!(sysctl_sched_boost_on_input).cast();
        let ms = core::ptr::addr_of!(sysctl_input_boost_ms).cast();
        (
            lunar::sync::read_once::read_u32::<0>(ty),
            lunar::sync::read_once::read_u32::<0>(ms),
        )
    }
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn boost_freq(cpu: PossibleCpu) -> u32 {
    // SAFETY: The OEM table read takes a possible CPU.
    unsafe { generated::walt_input_boost_oem_freq(cpu.id() as i32) }
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn boost_params() -> (u32, u32) {
    let mut boost = 0;
    let mut ms = 0;
    // SAFETY: The OEM hook writes the two locals only.
    unsafe { generated::walt_input_boost_oem_params(&mut boost, &mut ms) };
    (boost, ms)
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_select(ty: u32, code: u32) -> bool {
    // SAFETY: The OEM selection reads its table and stores one scalar, safe in atomic context.
    unsafe { generated::walt_input_boost_oem_select(ty, code) }
}

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn oem_reset() {
    // SAFETY: The OEM reset stores one scalar.
    unsafe { generated::walt_input_boost_oem_reset() };
}

#[no_mangle]
extern "C" fn input_boost_init() -> c_int {
    crate::input_boost::init()
}

#[lunar::c_fn(do_input_boost)]
fn do_input_boost_rust(_work: *mut bindings::work_struct) {
    crate::input_boost::boost();
}

#[lunar::c_fn(do_input_boost_rem)]
fn do_input_boost_rem_rust(_work: *mut bindings::work_struct) {
    crate::input_boost::remove();
}

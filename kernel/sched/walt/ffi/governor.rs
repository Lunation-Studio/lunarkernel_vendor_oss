// SPDX-License-Identifier: GPL-2.0-only

//! Bindgen views of the C-visible WALT governor state.

use super::generated as raw;
use crate::governor;
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    mem::{
        offset_of,
        size_of,
        MaybeUninit, //
    },
    ptr::{
        self,
        addr_of,
        addr_of_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicI32,
        AtomicI64,
        AtomicPtr,
        AtomicU32,
        AtomicU64,
        AtomicUsize,
        Ordering, //
    }, //
};
use lunar::{
    bindings,
    cpu::{
        CpuMaskRef,
        PossibleCpu, //
    },
    cpufreq::governor::Policy,
    irq_work::IrqWork,
    kthread::worker::{
        Work,
        Worker, //
    },
    prelude::*,
    sync::{
        rcu,
        IrqSaveSpinGuard, //
    }, //
};

mod env;
mod lifecycle;
mod sysfs;

pub(crate) use env::*;
pub(crate) use lifecycle::{
    fast_switch_failure,
    Attached,
    Owned,
    Update, //
};

pub(crate) const ZONES: usize = raw::MAX_ZONES as usize;
pub(crate) const CLUSTERS: usize = raw::MAX_CLUSTERS as usize;

const _: () = {
    assert!(size_of::<raw::waltgov_cpu>() == 88);
    assert!(offset_of!(raw::waltgov_cpu, cb) == 0);
};

#[export_name = "waltgov_cpu"]
#[link_section = ".data..percpu"]
static mut CPU: MaybeUninit<raw::waltgov_cpu> = MaybeUninit::zeroed();

#[export_name = "waltgov_cb_data"]
#[link_section = ".data..percpu"]
static mut CALLBACK: *mut raw::waltgov_callback = ptr::null_mut();

#[export_name = "cached_tunables"]
#[link_section = ".data..percpu"]
static mut CACHE: *mut raw::waltgov_tunables = ptr::null_mut();

#[export_name = "waltgov_disabled"]
#[link_section = ".data"]
static mut DISABLED: bool = true;

#[export_name = "cluster_zones_initialized"]
#[link_section = ".bss"]
static mut INITIALIZED_ZONES: [i32; CLUSTERS] = [0; CLUSTERS];

static DEFAULT_TARGET: i32 = 0;

#[derive(Clone, Copy)]
pub(crate) struct State<'a>(
    NonNull<raw::waltgov_policy>,
    PhantomData<&'a raw::waltgov_policy>,
);

#[derive(Clone, Copy)]
pub(crate) struct Cpu(NonNull<raw::waltgov_cpu>);

#[derive(Clone, Copy)]
pub(crate) struct Tunables<'a>(
    NonNull<raw::waltgov_tunables>,
    PhantomData<&'a raw::waltgov_tunables>,
);

#[repr(C)]
struct TunableStorage {
    raw: raw::waltgov_tunables,
    policy: NonNull<raw::waltgov_policy>,
    targets: UnsafeCell<Option<KVec<i32>>>,
}

macro_rules! sample_field {
    ($getter:ident, $typ:ty, $atomic:ty, $($field:ident).+ $(as $cast:ty)?) => {
        #[inline(always)]
        pub(crate) fn $getter(self) -> $typ {
            // SAFETY: The pinned C field has the atomic's native width and alignment.
            unsafe { <$atomic>::from_ptr(addr_of_mut!((*self.0.as_ptr()).$($field).+)) }
                .load(Ordering::Relaxed) $(as $cast)?
        }
    };
}

macro_rules! scalar {
    ($getter:ident, $setter:ident, $typ:ty, $atomic:ty, $field:ident) => {
        sample_field!($getter, $typ, $atomic, $field);

        #[inline(always)]
        pub(crate) fn $setter(self, value: $typ) {
            // SAFETY: The pinned C field has the atomic's native width and alignment.
            unsafe { <$atomic>::from_ptr(addr_of_mut!((*self.0.as_ptr()).$field)) }
                .store(value, Ordering::Relaxed);
        }
    };
}

impl<'a> State<'a> {
    scalar!(last_ws, set_last_ws, u64, AtomicU64, last_ws);

    scalar!(cycles, set_cycles, u64, AtomicU64, curr_cycles);

    scalar!(
        last_cycle,
        set_last_cycle,
        u64,
        AtomicU64,
        last_cyc_update_time
    );

    scalar!(avg_cap, set_avg_cap, usize, AtomicUsize, avg_cap);

    scalar!(
        hispeed_cond,
        set_hispeed_cond,
        usize,
        AtomicUsize,
        hispeed_cond_util
    );

    scalar!(
        last_update,
        set_last_update,
        u64,
        AtomicU64,
        last_freq_update_time
    );

    scalar!(min_rate, set_min_rate, i64, AtomicI64, min_rate_limit_ns);

    scalar!(up_rate, set_up_rate, i64, AtomicI64, up_rate_delay_ns);

    scalar!(down_rate, set_down_rate, i64, AtomicI64, down_rate_delay_ns);

    scalar!(next, set_next, u32, AtomicU32, next_freq);

    scalar!(cached, set_cached, u32, AtomicU32, cached_raw_freq);

    scalar!(driving, set_driving, u32, AtomicU32, driving_cpu);

    scalar!(ipc_freq, set_ipc_freq, u32, AtomicU32, ipc_smart_freq);

    scalar!(
        limits_changed,
        set_limits_changed,
        bool,
        AtomicBool,
        limits_changed
    );

    scalar!(
        needs_update,
        set_needs_update,
        bool,
        AtomicBool,
        need_freq_update
    );

    scalar!(thermal, set_thermal, bool, AtomicBool, thermal_isolated);

    scalar!(rtg, set_rtg, bool, AtomicBool, rtg_boost_flag);

    scalar!(hispeed, set_hispeed, bool, AtomicBool, hispeed_flag);

    scalar!(
        conservative,
        set_conservative,
        bool,
        AtomicBool,
        conservative_pl_flag
    );

    #[inline(always)]
    pub(crate) fn policy(self) -> Policy<'a> {
        // SAFETY: A published state always belongs to a live CPUFreq policy for this scope.
        unsafe {
            Policy::from_raw(NonNull::new_unchecked(
                addr_of!((*self.0.as_ptr()).policy).read(),
            ))
        }
    }

    #[inline(always)]
    pub(crate) fn tunables(self) -> Tunables<'a> {
        // SAFETY: Init sets tunables before publication, and exit drains all readers first.
        unsafe {
            Tunables(
                NonNull::new_unchecked(addr_of!((*self.0.as_ptr()).tunables).read()),
                PhantomData,
            )
        }
    }

    #[inline(always)]
    fn zone_ptr(self, index: usize) -> Option<NonNull<raw::waltgov_zones>> {
        if index >= ZONES {
            return None;
        }
        // SAFETY: The bounded index selects a zone within the pinned policy.
        unsafe {
            let zone = addr_of_mut!((*self.0.as_ptr()).zone_util)
                .cast::<raw::waltgov_zones>()
                .add(index);
            Some(NonNull::new_unchecked(zone))
        }
    }

    #[inline(always)]
    pub(crate) fn zone_threshold(self, index: usize) -> i32 {
        self.zone_ptr(index).map_or(-1, |zone| {
            // SAFETY: The live aligned field is sampled concurrently with sysfs stores.
            unsafe { AtomicI32::from_ptr(addr_of_mut!((*zone.as_ptr()).util_thresh)) }
                .load(Ordering::Relaxed)
        })
    }

    #[inline(always)]
    pub(crate) fn zone_factor(self, index: usize) -> i32 {
        self.zone_ptr(index).map_or(-1, |zone| {
            // SAFETY: The live aligned field is sampled concurrently with sysfs stores.
            unsafe { AtomicI32::from_ptr(addr_of_mut!((*zone.as_ptr()).inflate_factor)) }
                .load(Ordering::Relaxed)
        })
    }

    pub(crate) fn set_zone(self, index: usize, threshold: i32, factor: i32) {
        if let Some(zone) = self.zone_ptr(index) {
            // SAFETY: The update lock serializes writers. Atomic samples also support the
            // exported mapper, which can read zones without holding the update lock.
            unsafe {
                let zone = zone.as_ptr();
                AtomicI32::from_ptr(addr_of_mut!((*zone).util_thresh))
                    .store(threshold, Ordering::Relaxed);
                AtomicI32::from_ptr(addr_of_mut!((*zone).inflate_factor))
                    .store(factor, Ordering::Relaxed);
            }
        }
    }

    #[inline(always)]
    fn update_lock(self) -> *mut bindings::raw_spinlock_t {
        // SAFETY: The lock is an initialized field of the pinned governor state.
        unsafe { addr_of_mut!((*self.0.as_ptr()).update_lock) }
    }

    #[inline(always)]
    pub(crate) fn lock_irq(self) -> IrqSaveSpinGuard<bindings::raw_spinlock_t> {
        // SAFETY: The governor callers follow the original rq/update/work lock order.
        unsafe { IrqSaveSpinGuard::raw(self.update_lock()) }
    }

    #[inline(always)]
    fn irq(self) -> NonNull<bindings::irq_work> {
        // SAFETY: The projected address is non-null and pinned inside state.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*self.0.as_ptr()).irq_work)) }
    }

    #[inline(always)]
    fn work(self) -> NonNull<bindings::kthread_work> {
        // SAFETY: The projected address is non-null and pinned inside state.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*self.0.as_ptr()).work)) }
    }

    #[inline(always)]
    fn worker(self) -> NonNull<bindings::kthread_worker> {
        // SAFETY: The projected address is non-null and pinned inside state.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*self.0.as_ptr()).worker)) }
    }

    #[inline(always)]
    pub(crate) fn queue(self) {
        // SAFETY: The embedded item and callback data stay live and pinned. The C helper
        // queues on the running CPU, or on an online fallback for an offline caller.
        // After hook removal and the submitters' RCU grace period, stop waits for BUSY
        // and then for any overlapping IRQ invocations before cancelling worker work.
        unsafe { raw::walt_gov_queue_irq(self.irq().as_ptr()) };
    }

    #[cfg(CONFIG_SCHED_WALT_STATS)]
    pub(crate) fn count_reasons(self) {
        // SAFETY: The update lock covers the reason fields read by the stats interface.
        unsafe { raw::walt_gov_count_reasons(self.0.as_ptr()) };
    }
}

#[inline(always)]
pub(crate) fn cpu_slot(index: PossibleCpu) -> Cpu {
    // SAFETY: A possible CPU indexes the kernel's permanent per-CPU storage.
    unsafe {
        Cpu(NonNull::new_unchecked(
            index.offset().ptr(addr_of_mut!(CPU).cast()),
        ))
    }
}

#[inline(always)]
pub(crate) fn mask_cpus(mask: CpuMaskRef<'_>) -> impl Iterator<Item = PossibleCpu> + '_ {
    mask.iter().map(|index| {
        // SAFETY: CPUFreq and WALT provide masks that are subsets of the possible mask.
        unsafe { PossibleCpu::new_unchecked(index) }
    })
}

impl Cpu {
    scalar!(id, set_id, u32, AtomicU32, cpu);

    scalar!(util, set_util, usize, AtomicUsize, util);

    scalar!(flags, set_flags, u32, AtomicU32, flags);

    scalar!(reasons, set_reasons, u32, AtomicU32, reasons);

    scalar!(rtg, set_rtg, bool, AtomicBool, rtg_boost_flag);

    scalar!(hispeed, set_hispeed, bool, AtomicBool, hispeed_flag);

    scalar!(
        conservative,
        set_conservative,
        bool,
        AtomicBool,
        conservative_pl_flag
    );

    sample_field!(nl, usize, AtomicUsize, walt_load.nl);

    sample_field!(pl, usize, AtomicUsize, walt_load.pl);

    sample_field!(
        non_boosted,
        u64,
        AtomicUsize,
        walt_load.non_boosted_load as u64
    );

    sample_field!(ws, u64, AtomicU64, walt_load.ws);

    sample_field!(rtg_active, bool, AtomicBool, walt_load.rtgb_active);

    sample_field!(ed_active, bool, AtomicBool, walt_load.ed_active);

    sample_field!(
        trailblazer,
        bool,
        AtomicBool,
        walt_load.trailblazer_boost_state
    );

    #[inline(always)]
    pub(crate) fn add_reason(self, reason: u32) {
        self.set_reasons(self.reasons() | reason);
    }

    #[inline(always)]
    fn policy_slot(&self) -> &AtomicPtr<raw::waltgov_policy> {
        // SAFETY: Per-CPU storage is permanent; the policy pointer is naturally aligned and
        // all live governor publications and reads of this field use this atomic view.
        unsafe { AtomicPtr::from_ptr(addr_of_mut!((*self.0.as_ptr()).wg_policy)) }
    }

    #[inline(always)]
    fn load_policy(self) -> Option<NonNull<raw::waltgov_policy>> {
        NonNull::new(self.policy_slot().load(Ordering::Acquire))
    }

    #[inline(always)]
    pub(crate) fn cpu(self) -> PossibleCpu {
        // SAFETY: The slot's CPU is written from the active mask before callback installation.
        unsafe { PossibleCpu::new_unchecked(self.id()) }
    }

    #[inline(always)]
    pub(crate) fn refresh(self, flags: u32) {
        let mut sample = MaybeUninit::<raw::walt_cpu_load>::uninit();
        let mut reasons = self.reasons();
        // SAFETY: With the caller's rq lock held, C fills all fields of the private sample.
        // Publish individual scalars for readers on other CPUs in the shared policy.
        unsafe {
            let util = raw::cpu_util_freq_walt(self.id() as i32, sample.as_mut_ptr(), &mut reasons);
            let sample = sample.assume_init();
            let load = addr_of_mut!((*self.0.as_ptr()).walt_load);
            AtomicUsize::from_ptr(addr_of_mut!((*load).nl)).store(sample.nl, Ordering::Relaxed);
            AtomicUsize::from_ptr(addr_of_mut!((*load).pl)).store(sample.pl, Ordering::Relaxed);
            AtomicU64::from_ptr(addr_of_mut!((*load).ws)).store(sample.ws, Ordering::Relaxed);
            AtomicBool::from_ptr(addr_of_mut!((*load).rtgb_active))
                .store(sample.rtgb_active, Ordering::Relaxed);
            AtomicBool::from_ptr(addr_of_mut!((*load).ed_active))
                .store(sample.ed_active, Ordering::Relaxed);
            AtomicUsize::from_ptr(addr_of_mut!((*load).non_boosted_load))
                .store(sample.non_boosted_load, Ordering::Relaxed);
            AtomicBool::from_ptr(addr_of_mut!((*load).trailblazer_boost_state))
                .store(sample.trailblazer_boost_state, Ordering::Relaxed);
            self.set_reasons(reasons);
            self.set_util(util);
            self.set_flags(flags);
        }
    }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
static OEM_GOVERNOR: AtomicPtr<raw::walt_gov_oem_hooks> = AtomicPtr::new(ptr::null_mut());

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[no_mangle]
pub(crate) extern "C" fn walt_gov_install_oem_hooks(hooks: *const raw::walt_gov_oem_hooks) {
    OEM_GOVERNOR.store(hooks.cast_mut(), Ordering::Release);
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
fn oem_governor() -> Option<&'static raw::walt_gov_oem_hooks> {
    // SAFETY: Initialization publishes an immutable descriptor and permanent C storage.
    // The acquire pairs with publication before registering the governor.
    unsafe { OEM_GOVERNOR.load(Ordering::Acquire).as_ref() }
}

#[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
#[inline(always)]
pub(crate) fn oem_sample(cpu: PossibleCpu, util: usize, max: usize, zone: (i32, i32)) {
    if let Some(hooks) = oem_governor() {
        let slot = cpu.offset().ptr(hooks.samples);
        // SAFETY: The possible-CPU offset relocates the published per-CPU base to a
        // live ABI-checked slot. The update lock serializes writers. The four naturally
        // aligned relaxed atomic stores retain the order and widths of C WRITE_ONCE.
        unsafe {
            AtomicUsize::from_ptr(addr_of_mut!((*slot).util)).store(util, Ordering::Relaxed);
            AtomicUsize::from_ptr(addr_of_mut!((*slot).max)).store(max, Ordering::Relaxed);
            AtomicI32::from_ptr(addr_of_mut!((*slot).threshold)).store(zone.0, Ordering::Relaxed);
            AtomicI32::from_ptr(addr_of_mut!((*slot).factor)).store(zone.1, Ordering::Relaxed);
        }
    }
}

impl Tunables<'_> {
    scalar!(up_us, set_up_us, u32, AtomicU32, up_rate_limit_us);

    scalar!(down_us, set_down_us, u32, AtomicU32, down_rate_limit_us);

    scalar!(hispeed_load, set_hispeed_load, u32, AtomicU32, hispeed_load);

    scalar!(hispeed_freq, set_hispeed_freq, u32, AtomicU32, hispeed_freq);

    scalar!(
        hispeed_cond_freq,
        set_hispeed_cond_freq,
        u32,
        AtomicU32,
        hispeed_cond_freq
    );

    scalar!(rtg_freq, set_rtg_freq, u32, AtomicU32, rtg_boost_freq);

    scalar!(
        adaptive_level,
        set_adaptive_level,
        u32,
        AtomicU32,
        adaptive_level_1
    );

    scalar!(
        adaptive_low,
        set_adaptive_low,
        u32,
        AtomicU32,
        adaptive_low_freq
    );

    scalar!(
        adaptive_high,
        set_adaptive_high,
        u32,
        AtomicU32,
        adaptive_high_freq
    );

    scalar!(
        kernel_level,
        set_kernel_level,
        u32,
        AtomicU32,
        adaptive_level_1_kernel
    );

    scalar!(
        kernel_low,
        set_kernel_low,
        u32,
        AtomicU32,
        adaptive_low_freq_kernel
    );

    scalar!(
        kernel_high,
        set_kernel_high,
        u32,
        AtomicU32,
        adaptive_high_freq_kernel
    );

    scalar!(pl, set_pl, bool, AtomicBool, pl);

    scalar!(boost, set_boost, i32, AtomicI32, boost);

    pub(crate) fn zone_pct(self, index: usize) -> (i32, i32) {
        if index >= ZONES {
            return (-1, -1);
        }
        // SAFETY: The index is valid, and each tuple element is read as a C scalar.
        unsafe {
            let zone = addr_of_mut!((*self.0.as_ptr()).zone_util_pct)
                .cast::<[i32; 2]>()
                .add(index)
                .cast::<i32>();
            (
                AtomicI32::from_ptr(zone).load(Ordering::Relaxed),
                AtomicI32::from_ptr(zone.add(1)).load(Ordering::Relaxed),
            )
        }
    }

    pub(crate) fn set_zone_pct(self, index: usize, threshold: i32, pct: i32) {
        if index < ZONES {
            // SAFETY: The index is valid and the caller holds sysfs/zone write serialization.
            unsafe {
                let zone = addr_of_mut!((*self.0.as_ptr()).zone_util_pct)
                    .cast::<[i32; 2]>()
                    .add(index)
                    .cast::<i32>();
                AtomicI32::from_ptr(zone).store(threshold, Ordering::Relaxed);
                AtomicI32::from_ptr(zone.add(1)).store(pct, Ordering::Relaxed);
            }
        }
    }

    #[inline(always)]
    fn target_lock(self) -> *mut bindings::spinlock_t {
        // SAFETY: All live tunable views come from the pinned tunable allocation.
        unsafe { addr_of_mut!((*self.0.as_ptr()).target_loads_lock) }
    }

    #[inline(always)]
    pub(crate) fn with_targets<R>(self, run: impl FnOnce(&[i32]) -> R) -> R {
        let _guard = self.lock_targets();
        // SAFETY: While holding the target spinlock the array and its length are stable.
        let values = unsafe {
            let tunables = self.0.as_ptr();
            core::slice::from_raw_parts(
                addr_of!((*tunables).target_loads).read(),
                addr_of!((*tunables).ntarget_loads).read() as usize,
            )
        };
        run(values)
    }

    #[inline(always)]
    fn lock_targets(self) -> IrqSaveSpinGuard<bindings::spinlock_t> {
        // SAFETY: The spinlock is live and acquired in the original update/sysfs lock order.
        unsafe { IrqSaveSpinGuard::acquire(self.target_lock(), lock_targets, unlock_targets) }
    }

    pub(crate) fn replace_targets(self, mut targets: KVec<i32>, convert: impl FnOnce(&mut [i32])) {
        let _guard = self.lock_targets();
        // SAFETY: Live tunables are the first field of TunableStorage. The target lock excludes
        // readers and writers throughout the pointer/length publication and old array drop.
        unsafe {
            let storage = self.0.as_ptr().cast::<TunableStorage>();
            let owner = (*addr_of!((*storage).targets)).get();
            drop(owner.replace(None));
            convert(&mut targets);
            addr_of_mut!((*self.0.as_ptr()).target_loads).write(targets.as_mut_ptr());
            addr_of_mut!((*self.0.as_ptr()).ntarget_loads).write(targets.len() as i32);
            owner.write(Some(targets));
        }
    }
}

#[inline(always)]
unsafe extern "C" fn lock_targets(lock: *mut bindings::spinlock_t) -> usize {
    // SAFETY: The guard's caller supplied a live spinlock.
    unsafe { raw::walt_avg_spin_lock(lock) }
}

#[inline(always)]
unsafe extern "C" fn unlock_targets(lock: *mut bindings::spinlock_t, flags: usize) {
    // SAFETY: The guard supplies the flags saved when acquiring this lock on the same CPU.
    unsafe { raw::walt_avg_spin_unlock(lock, flags) };
}

#[inline(always)]
pub(crate) fn zone_initialized(id: usize) -> bool {
    if id >= CLUSTERS {
        return false;
    }
    // SAFETY: The bounded index selects static C-facing scalar storage.
    unsafe {
        AtomicI32::from_ptr(addr_of_mut!(INITIALIZED_ZONES).cast::<i32>().add(id))
            .load(Ordering::Relaxed)
            != 0
    }
}

pub(crate) fn set_zone_initialized(id: usize) {
    if id < CLUSTERS {
        // SAFETY: The index is within the array and the zone writer lock serializes stores.
        unsafe {
            AtomicI32::from_ptr(addr_of_mut!(INITIALIZED_ZONES).cast::<i32>().add(id))
                .store(1, Ordering::Relaxed)
        };
    }
}

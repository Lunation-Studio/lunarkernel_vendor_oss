// SPDX-License-Identifier: GPL-2.0-only

//! Boot-parameter storage, counted cpufreq access and resident QoS requests.

use core::{
    fmt,
    mem::{
        self,
        MaybeUninit, //
    },
    ptr::{
        self,
        NonNull, //
    }, //
};
use lunar::{
    bindings,
    raw::Opaque, //
};

use lunar::{
    c_owned::DelayedWork,
    cpu::{
        PerCpuValue,
        PossibleCpu, //
    },
    log::{
        self,
        Level, //
    },
    time::msecs_to_jiffies, //
};

pub(crate) use lunar::time::delay::sleep_ms;

use super::generated;

pub(crate) use super::possible_cpus;

struct Request(MaybeUninit<generated::freq_qos_request>);

// SAFETY: Only a stable per-CPU address is exposed. Initialization and removal are ordered
// by the one WALT boot invocation and its delayed work; the kernel owns list synchronization.
unsafe impl Send for Request {}

pub(crate) enum Governor {
    Missing,
    Powersave,
    Other,
}

pub(crate) struct Policy(NonNull<bindings::cpufreq_policy>);

impl Policy {
    pub(crate) fn get(cpu: PossibleCpu) -> Option<Self> {
        // SAFETY: The CPU is possible, and cpufreq_cpu_get takes a policy reference.
        NonNull::new(unsafe { generated::cpufreq_cpu_get(cpu.id()) }).map(Self)
    }

    pub(crate) fn governor(&self) -> Governor {
        // SAFETY: The reference retains the policy. The boot governor and its name are live
        // while initialization samples them, as in the kernel's boot policy selection.
        let name = unsafe {
            let governor = self
                .0
                .as_ptr()
                .cast::<u8>()
                .add(generated::walt_cpufreq_abi_WALT_POLICY_GOVERNOR as usize)
                .cast::<*const u8>()
                .read_volatile();
            if governor.is_null() {
                return Governor::Missing;
            }
            let name = governor.add(generated::walt_cpufreq_abi_WALT_GOVERNOR_NAME as usize);
            core::slice::from_raw_parts(name, generated::CPUFREQ_NAME_LEN as usize)
        };
        match super::fixup::terminated(name) {
            b"" => Governor::Missing,
            b"powersave" => Governor::Powersave,
            _ => Governor::Other,
        }
    }

    pub(crate) fn keep_reference(self) {
        mem::forget(self);
    }

    fn add(
        &self,
        cpu: PossibleCpu,
        slots: &'static PerCpuValue<Request>,
        kind: generated::freq_qos_req_type,
        value: i32,
    ) -> i32 {
        // SAFETY: This boot operation owns its stable request slot, and the retained policy
        // owns its frequency constraints. The installed boot policy outlives its requests.
        unsafe {
            let constraints = self
                .0
                .as_ptr()
                .cast::<u8>()
                .add(generated::walt_cpufreq_abi_WALT_POLICY_CONSTRAINTS as usize);
            let request = ptr::addr_of_mut!((*slots.slot(cpu.offset())).0).cast();
            generated::freq_qos_add_request(constraints.cast(), request, kind, value)
        }
    }

    pub(crate) fn add_minimum(&self, cpu: PossibleCpu, value: i32) -> i32 {
        self.add(
            cpu,
            &QOS_MIN,
            generated::freq_qos_req_type_FREQ_QOS_MIN,
            value,
        )
    }

    pub(crate) fn add_maximum(&self, cpu: PossibleCpu, value: i32) -> i32 {
        self.add(
            cpu,
            &QOS_MAX,
            generated::freq_qos_req_type_FREQ_QOS_MAX,
            value,
        )
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        // SAFETY: This releases the reference owned by this handle.
        unsafe { generated::cpufreq_cpu_put(self.0.as_ptr()) };
    }
}

struct RemovalWork(Opaque<bindings::delayed_work>);

// SAFETY: WALT initializes and queues the item once at a permanent address. Only the
// workqueue API touches the embedded work after publication.
unsafe impl Sync for RemovalWork {}

lunar::params! {
    pub(crate) MIDPOINT_FREQ: i32 {
        default: 1_900_000,
        perm: root_read,
        symbol: true,
        prefix: sched_walt,
        description: "Midpoint frequency in kHz that the boot-time midpoint QoS request holds the CPUs at.",
    },
    pub(crate) QOS_TIMEOUT_MS: i32 {
        default: -1,
        perm: root_read,
        symbol: true,
        prefix: sched_walt,
        description: "Timeout in milliseconds of the midpoint QoS request; -1 means no timeout.",
    },
}

#[link_section = ".data..percpu"]
static QOS_MAX: PerCpuValue<Request> = PerCpuValue::new(Request(MaybeUninit::zeroed()));

#[link_section = ".data..percpu"]
static QOS_MIN: PerCpuValue<Request> = PerCpuValue::new(Request(MaybeUninit::zeroed()));

static QOS_REMOVE_WORK: RemovalWork = RemovalWork(Opaque::uninit());

#[cfg(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS)]
pub(crate) fn boot_midpoint_frequency() -> (u32, Option<i32>) {
    let mut project = 0;
    // SAFETY: The provider resolves before initialization and writes a local output only.
    let frequency = unsafe { generated::walt_oem_boot_midpoint_frequency(&mut project) };
    (project, (frequency != 0).then_some(frequency))
}

pub(crate) fn error(args: fmt::Arguments<'_>) {
    log::raw(Level::Err, args);
}

pub(crate) fn info(args: fmt::Arguments<'_>) {
    log::raw(Level::Info, args);
}

pub(crate) fn remove_minimum(cpu: PossibleCpu) {
    // SAFETY: The removal work runs after initialization has installed every minimum request.
    unsafe {
        generated::freq_qos_remove_request(
            ptr::addr_of_mut!((*QOS_MIN.slot(cpu.offset())).0).cast(),
        )
    };
}

pub(crate) fn schedule_removal(milliseconds: u32) {
    // SAFETY: The work item is permanent storage. The boot path initializes it here, before
    // scheduling it, once, and its C callback stays resident.
    let work = unsafe {
        let work = DelayedWork::from_raw(QOS_REMOVE_WORK.0.get());
        work.init(
            Some(generated::midpoint_qos_remove_work),
            c"walt_qos_work",
            lunar::sync::static_lock_class!(),
            lunar::sync::static_lock_class!(),
        );
        work
    };
    work.schedule(msecs_to_jiffies(milliseconds));
}

#[lunar::c_fn(midpoint_qos_remove_work)]
fn midpoint_qos_remove_work_rust(_work: *mut bindings::work_struct) {
    crate::midpoint::remove_minimum();
}

#[no_mangle]
extern "C" fn midpoint_init() {
    crate::midpoint::init();
}

lunar::indirect_call! {
    walt_read_hw_project {
        glue: true,
    },
}

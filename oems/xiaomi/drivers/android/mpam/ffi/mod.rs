// SPDX-License-Identifier: GPL-2.0-only

//! The MPAM system registers, the CPU probe, and the SCMI transport and lock of scmi.c.

#![allow(unsafe_code)]

use core::{
    arch::asm,
    marker::PhantomData,
    sync::atomic::{
        fence,
        AtomicU32,
        Ordering, //
    }, //
};
use lunar::{
    bindings::task_struct,
    cpu,
    error::to_result,
    export::Object,
    prelude::*,
    sync::IrqSaveGuard,
    task::Task, //
};

/// The transport functions of `mpam.h` and the system capability bitmap.
mod raw {
    #![allow(
        dead_code,
        non_camel_case_types,
        non_upper_case_globals,
        unreachable_pub,
        reason = "bindgen output keeps the C names and declares every listed item"
    )]

    // The kernel typedefs that the generated prototypes name; bindgen generates no type here.
    use lunar::bindings::{
        bool_,
        u8_, //
    };

    include!("ffi_bindings.rs");
}

lunar::export_var! {
    /// `mpam_arch_initd`, defined and exported by scmi.c; mpam_policy reads it.
    INITD: i32 = mpam_arch_initd;
}

/// The PARTID count that every CPU supports, or 0 without MPAM; set once by [`validate_cpus`].
static PARTID_COUNT: AtomicU32 = AtomicU32::new(0);

/// Whether the system has MPAM (C `system_supports_mpam()`).
///
/// The C alternative is patched from the same bit of the finalized system capabilities, before
/// any initcall runs and when a module loads.
fn system_supports_mpam() -> bool {
    let cap = raw::ARM64_MPAM as usize;
    let bits = c_ulong::BITS as usize;
    // SAFETY: the kernel finalizes system_cpucaps before initcalls and module loads and does not
    // write it afterwards; the copy reads the whole bitmap without forming a reference.
    let caps = unsafe { core::ptr::addr_of!(raw::system_cpucaps).read() };
    caps[cap / bits] >> (cap % bits) & 1 != 0
}

/// This CPU's PARTID count (`MPAMIDR_EL1.PARTID_MAX + 1`), or 0 when ID_AA64PFR0_EL1 reports no
/// MPAM.
fn cpu_partid_count() -> u32 {
    let pfr0: u64;
    let idr: u64;
    // SAFETY: ID_AA64PFR0_EL1 is readable at EL1 on every arm64 CPU. MPAMIDR_EL1 is read only after
    // its MPAM field reports MPAM on this CPU. Both reads have no side effects.
    unsafe {
        asm!("mrs {}, id_aa64pfr0_el1", out(reg) pfr0, options(nomem, nostack, preserves_flags));
        if (pfr0 >> 40) & 0xf == 0 {
            return 0;
        }
        asm!("mrs {}, s3_0_c10_c4_4", out(reg) idr, options(nomem, nostack, preserves_flags));
    }
    (idr & 0xffff) as u32 + 1
}

/// Finds the PARTID count, at most `limit`, that every CPU supports; 0 unless the system has MPAM
/// and every present CPU is online. Call once, from module init.
pub(crate) fn validate_cpus(limit: u32) -> u32 {
    let count = AtomicU32::new(limit);
    let count = cpu::with_online_cpus(|online| {
        let lower = || {
            count.fetch_min(cpu_partid_count(), Ordering::Relaxed);
        };
        // on_each waits for every CPU, so the minimum is complete when it returns.
        if system_supports_mpam() && online.all_present() && online.on_each(&lower).is_ok() {
            count.load(Ordering::Relaxed)
        } else {
            0
        }
    });
    PARTID_COUNT.store(count, Ordering::Relaxed);
    if count == 0 {
        lunar::pr_raw!(info, "mpam_arch: MPAM unavailable on all present CPUs\n");
    }
    count
}

/// The PARTID count that [`validate_cpus`] found.
pub(crate) fn partid_count() -> u32 {
    PARTID_COUNT.load(Ordering::Relaxed)
}

/// Puts `partid` into MPAM0_EL1 and MPAM1_EL1 of this CPU for data and instructions, with MPAM
/// enabled at EL1. Does nothing for a PARTID at or above the supported count.
pub(crate) fn write_partid(partid: u32) {
    if partid >= partid_count() {
        return;
    }
    let partid = u64::from(partid);
    let fields = ((partid << 16) & 0xffff_0000) | (partid & 0xffff);
    let _irq = IrqSaveGuard::new();
    // SAFETY: a nonzero count means that every present CPU implements MPAM, so both registers
    // exist on this CPU. IRQs stay off for the read-modify-write. The ISB makes the new PARTID
    // apply before the following instructions, as in C.
    unsafe {
        let el0: u64;
        let el1: u64;
        asm!("mrs {}, s3_0_c10_c5_1", out(reg) el0, options(nostack, preserves_flags));
        asm!("mrs {}, s3_0_c10_c5_0", out(reg) el1, options(nostack, preserves_flags));
        let next_el0 = (el0 & !0xffff_ffff) | fields;
        let next_el1 = (el1 & 0xffff_0000_0000_0000) | next_el0 | (1u64 << 63);
        if next_el0 != el0 || next_el1 != el1 {
            asm!("msr s3_0_c10_c5_1, {}", in(reg) next_el0, options(nostack, preserves_flags));
            asm!("msr s3_0_c10_c5_0, {}", in(reg) next_el1, options(nostack, preserves_flags));
            asm!("isb", options(nostack, preserves_flags));
        }
    }
}

/// An export's `struct task_struct *` argument, which the export refuses when NULL.
pub(crate) type TaskArg = Object<task_struct>;

/// The task of an export's argument.
pub(crate) fn task(arg: &TaskArg) -> &Task {
    // SAFETY: the export borrows the argument for the call, and its C caller keeps the task
    // live for that call.
    unsafe { Task::from_raw(arg.as_ptr()) }
}

/// Publishes `mpam_arch_initd = 1` after everything before it (C `smp_store_release()`).
pub(crate) fn set_initialized() {
    fence(Ordering::Release);
    INITD.set(1);
}

/// The registered SCMI driver of scmi.c. Dropping it unregisters the driver.
pub(crate) struct ScmiDriver(());

impl ScmiDriver {
    /// Registers the driver, whose probe can run before this returns.
    pub(crate) fn register() -> Result<Self> {
        // SAFETY: module init registers the one static driver once; the probe only needs the
        // PARTID count, which validate_cpus has stored.
        to_result(unsafe { raw::xiaomi_mpam_register_scmi() })?;
        Ok(Self(()))
    }
}

impl Drop for ScmiDriver {
    fn drop(&mut self) {
        // SAFETY: register succeeded, and nothing else unregisters the driver.
        unsafe { raw::xiaomi_mpam_unregister_scmi() };
    }
}

/// Holds the transport lock of scmi.c, which serializes requests and percent updates against
/// transport removal.
pub(crate) struct TransportGuard(PhantomData<*mut ()>);

impl TransportGuard {
    /// Takes the lock, sleeping if needed. Call in process context.
    pub(crate) fn lock() -> Self {
        // SAFETY: the mutex is static; the guard is not Send, so this task unlocks it in drop.
        unsafe { raw::xiaomi_mpam_lock() };
        Self(PhantomData)
    }

    /// The transport, usable while the lock is held.
    pub(crate) fn transport(&mut self) -> Transport<'_> {
        Transport(PhantomData)
    }
}

impl Drop for TransportGuard {
    fn drop(&mut self) {
        // SAFETY: lock took the mutex on this task.
        unsafe { raw::xiaomi_mpam_unlock() };
    }
}

/// Proof that this task holds the transport lock; like the guard, it stays on this task.
pub(crate) struct Transport<'a>(PhantomData<(&'a mut (), *mut ())>);

/// A cache portion request: 16 bytes to set, or a 4-byte PARTID that the reply overwrites with
/// 8 bytes.
pub(crate) enum Portion<'a> {
    Set(&'a mut [u8; 16]),
    Get(&'a mut [u8; 8]),
}

impl Transport<'_> {
    /// Sends one request through the SCMI vendor protocol; `ENODEV` without a probed device.
    pub(crate) fn xfer(&mut self, request: Portion<'_>) -> Result {
        let (payload, set) = match request {
            Portion::Set(payload) => (payload.as_mut_ptr(), true),
            Portion::Get(payload) => (payload.as_mut_ptr(), false),
        };
        // SAFETY: the transport proves that the lock is held, as xfer asserts. A set sends 16
        // bytes and a get sends 4 and receives 8, which the borrowed payload holds.
        to_result(unsafe { raw::xiaomi_mpam_xfer(payload, set) })
    }
}

/// The probe in scmi.c calls this with the transport lock held, after it stores the transport.
#[no_mangle]
extern "C" fn xiaomi_mpam_defaults() {
    crate::set_defaults(&mut Transport(PhantomData));
}

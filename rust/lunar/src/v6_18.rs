// SPDX-License-Identifier: GPL-2.0

//! The `lunar` crate on 6.18: a facade.
//!
//! What `lunar` ports from 6.18 to 6.12 is re-exported from 6.18's `kernel` crate under the
//! same paths. The modules that `lunar` has on both branches use the same source files as on
//! 6.12: `vendor_hook`, `debugfs` (its file operations set an owner), `firmware` (not built in
//! 6.18's `kernel`), `i2c` and `pwm` (not in 6.18's `kernel`), plus the shared procfs, sysfs,
//! parameter/export, task/MM/cgroup/CPU, cpufreq and kthread APIs, with incremental
//! bindings and C helpers (`bindings`, `v6.18/bindgen_allowlist`, `helpers_common.c` and
//! `v6.18/helpers.c`). A module
//! that uses `lunar::...` paths builds on both branches from one source; `README.md` lists what
//! still differs.
//!
//! The crate is built into vmlinux next to `kernel` (vendor feature `rust/lunar`,
//! `patches/android17-6.18/0001-rust-build-the-lunar-crate.patch`). A module opts in with
//! `rustflags-y += --extern lunar` in its Makefile.

#![no_std]
#![feature(allow_internal_unsafe)]
#![feature(allow_internal_unstable)]
#![feature(cfi_encoding)]
#![expect(
    internal_features,
    reason = "the lunar macros need allow_internal_unsafe and allow_internal_unstable"
)]
#![warn(clippy::undocumented_unsafe_blocks)]

// Ensure conditional compilation based on the kernel configuration works.
#[cfg(not(CONFIG_LUNAR_RUST))]
compile_error!("Missing kernel configuration for conditional compilation");

pub use kernel::clk;

#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
#[path = "driver/regulator/counted.rs"]
mod counted_regulator;

/// Native regulator APIs plus an owner for legacy counted control interfaces.
pub mod regulator {
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub use super::counted_regulator::Consumer;
    pub use kernel::regulator::*;
}

/// Kernel time APIs plus the shared jiffies accessor.
pub mod time {
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub use super::bus_time::{
        delay_micros,
        tick_millis, //
    };
    #[cfg(CONFIG_LUNAR_RUST_NETWORK)]
    pub use super::timer_list::{
        Timer,
        TimerKey,
        TimerOwner, //
    };
    pub use kernel::time::*;

    /// Kernel delay APIs plus the process-context sleeps that the android16-6.12 crate provides.
    pub mod delay {
        pub use kernel::time::delay::*;

        /// Sleeps in process context using the kernel's uninterruptible millisecond sleep.
        #[inline]
        pub fn sleep_ms(milliseconds: u32) {
            // SAFETY: The caller uses process context and msleep accepts an unsigned millisecond
            // count.
            unsafe { crate::bindings::msleep(milliseconds) };
        }

        /// Sleeps in process context with no slack and with `TASK_INTERRUPTIBLE` state.
        #[inline]
        pub fn sleep_interruptible_us(microseconds: crate::ffi::c_ulong) {
            // SAFETY: Equal bounds are permitted and TASK_INTERRUPTIBLE is a valid sleep state.
            unsafe {
                crate::bindings::usleep_range_state(
                    microseconds,
                    microseconds,
                    crate::bindings::TASK_INTERRUPTIBLE,
                )
            };
        }
    }

    /// The clocks that this facade reads from C.
    #[derive(Clone, Copy)]
    enum Clock {
        Jiffies,
        BootNs,
    }

    /// Reads `clock`; folds to one call for a constant `clock`.
    #[inline(always)]
    fn read(clock: Clock) -> u64 {
        // SAFETY: neither call has preconditions: get_jiffies_64 handles the counter sampling
        // protocol in any context, and ktime_get_boottime only reads the timekeeper under its
        // sequence count, which boot_ms documents as "not in NMI". Boot time is never negative.
        unsafe {
            match clock {
                Clock::Jiffies => crate::bindings::shim_jiffies64(),
                Clock::BootNs => crate::bindings::ktime_get_boottime() as u64,
            }
        }
    }

    /// Samples 64-bit jiffies without a caller-held lock, in any context.
    pub fn jiffies64() -> u64 {
        read(Clock::Jiffies)
    }

    /// Boot time (`CLOCK_BOOTTIME`, suspend included) in ms, truncated to 32 bits.
    ///
    /// The clock and unit of the `since_ms` values of `core/state` and `core/ctx`, not their
    /// values: those map 0 to 1 (and core/ctx test hooks add an offset), while this can return
    /// 0. Not in NMI.
    pub fn boot_ms() -> u32 {
        (read(Clock::BootNs) / 1_000_000) as u32
    }
}

#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "kernel/time/bus.rs"]
mod bus_time;

#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "kernel/time/timer_list.rs"]
mod timer_list;

/// Kernel CPU masks and the CPU identifier used by their methods.
pub mod cpumask {
    pub use super::stack_cpumask::StackCpumask;
    pub use kernel::cpu::CpuId;
    pub use kernel::cpumask::*;
}

#[path = "kernel/cpumask/stack.rs"]
mod stack_cpumask;

pub use kernel::{
    device,
    device_id,
    devres,
    io,
    irq,
    platform,
    revocable, //
};

#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "driver/probe.rs"]
mod probe;

/// Kernel driver registration and bus probe status.
pub mod driver {
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub use crate::probe::ProbeError;
    pub use kernel::driver::*;
}

#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
#[path = "sys/chrdev.rs"]
pub mod chrdev;
#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
#[path = "driver/gpio.rs"]
pub mod gpio;
#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
#[path = "driver/platform_pm.rs"]
pub mod platform_pm;
#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
#[path = "driver/wake_irq.rs"]
pub mod wake_irq;

#[path = "driver/of/node.rs"]
mod of_node;

/// Kernel OF APIs and the shared counted-node extension.
pub mod of {
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    pub use super::of_node::DeviceNode;
    pub use super::of_node::{
        Node,
        OwnedString, //
    };
    pub use kernel::of::*;
}

// The shared module frontend adds final restricted-hook registration. The native
// declaration still delegates to 6.18's kernel proc macro, which accepts authors.
/// Forwards the normalized module declaration to the pinned kernel proc macro.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_module_native {
    ($($fields:tt)*) => { ::kernel::prelude::module! { $($fields)* } };
}

/// Expands only the arm of the branch being built, as C `#if LINUX_VERSION_CODE` around
/// branch-specific code.
///
/// Both arms must be present, in this order; the other arm is dropped before name resolution, so
/// it may name hooks or items that exist only on its branch:
///
/// ```ignore
/// lunar::branch! {
///     android16_6_12 => { /* 6.12 items */ }
///     android17_6_18 => { /* 6.18 items */ }
/// }
/// ```
///
/// The matching C:
///
/// ```c
/// #if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
/// /* 6.12 code */
/// #else
/// /* 6.18 code */
/// #endif
/// ```
#[macro_export]
macro_rules! branch {
    (android16_6_12 => { $($a:tt)* } $(,)? android17_6_18 => { $($b:tt)* } $(,)?) => {
        $($b)*
    };
}

/// The module metadata that 6.18's kernel `module!` emits, for `module!` with `permanent: true`.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_module_metadata {
    ($type:tt, $name:literal) => {
        /// The type of the module that `module!` declares.
        type LocalModule = $type;

        impl ::kernel::ModuleMetadata for $type {
            const NAME: &'static ::kernel::str::CStr = ::kernel::c_str!($name);
        }
    };
}

#[path = "sys/module.rs"]
pub mod module;
#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "sys/module_version.rs"]
#[doc(hidden)]
pub mod module_version;

pub use kernel::{
    dev_alert,
    dev_crit,
    dev_dbg,
    dev_emerg,
    dev_err,
    dev_info,
    dev_notice,
    dev_printk,
    dev_warn, //
};
pub use kernel::{
    impl_device_context_deref,
    impl_device_context_into_aref,
    impl_has_hr_timer, //
};
pub use kernel::{
    module_device_table,
    module_driver,
    module_platform_driver,
    of_device_table, //
};

/// Synchronisation primitives: the kernel crate's plus lunar's own (the same set as on 6.12).
pub mod sync {
    pub use super::global::{
        Global,
        GlobalGuard, //
    };
    pub use super::irq_guard::{
        IrqPreemptGuard,
        IrqSaveGuard, //
    };
    pub use super::irq_spin::IrqSaveSpinGuard;
    pub use super::static_mutex::{
        StaticMutex,
        StaticMutexGuard, //
    };
    pub use super::static_rwsem::{
        RwsemGuard,
        StaticRwsem, //
    };
    pub use super::static_spin::StaticSpin;
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub use super::wait_queue::WaitQueue;
    pub use kernel::static_lock_class;
    pub use kernel::sync::{
        aref,
        barrier,
        global_lock,
        new_condvar,
        new_mutex,
        new_spinlock,
        rcu,
        Arc,
        ArcBorrow,
        Completion,
        CondVar,
        LockClassKey,
        LockedBy,
        Mutex,
        MutexGuard,
        SpinLock,
        SpinLockGuard,
        UniqueArc, //
    };

    pub mod read_once;
}

#[path = "sync/global.rs"]
mod global;
#[path = "sync/irq_spin.rs"]
mod irq_spin;
#[path = "sync/static_mutex.rs"]
mod static_mutex;
#[path = "sync/static_spin.rs"]
mod static_spin;

#[path = "prelude.rs"]
pub mod prelude;

#[path = "base/alloc.rs"]
pub mod alloc;
#[path = "../bindgen/v6_18/bindings.rs"]
pub mod bindings;
#[cfg(CONFIG_BLOCK)]
#[path = "block/mod.rs"]
pub mod block;
#[cfg(CONFIG_BLOCK)]
#[path = "block/v6_18.rs"]
mod block_abi;
#[path = "compat/v6_18.rs"]
mod compat;
#[path = "base/error.rs"]
pub mod error;
#[path = "base/ffi.rs"]
pub mod ffi;
#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "net/genl.rs"]
pub mod genl;
#[path = "base/marker.rs"]
pub mod marker;
#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "net/device.rs"]
pub mod netdev;
#[path = "net/netfilter.rs"]
pub mod netfilter;
#[path = "net/netlink.rs"]
pub mod netlink;
#[path = "base/raw.rs"]
pub mod raw;
#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "net/skb.rs"]
pub mod skb;
#[path = "base/str.rs"]
pub mod str;
#[path = "base/uaccess.rs"]
pub mod uaccess;

#[path = "driver/debugfs.rs"]
pub mod debugfs;
#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "driver/dma.rs"]
pub mod dma;
#[path = "driver/firmware.rs"]
pub mod firmware;
#[path = "driver/i2c.rs"]
pub mod i2c;
#[path = "driver/pwm.rs"]
pub mod pwm;
#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "driver/spi.rs"]
pub mod spi;
#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "sync/wait_queue.rs"]
mod wait_queue;

#[path = "sys/hooks.rs"]
pub mod hooks;
#[path = "sys/vendor_hook.rs"]
pub mod vendor_hook;

#[path = "kernel/cgroup.rs"]
pub mod cgroup;
#[path = "core/mod.rs"]
pub mod core;
#[path = "kernel/cpu.rs"]
pub mod cpu;
#[path = "kernel/cpufreq.rs"]
pub mod cpufreq;
#[path = "sys/export.rs"]
pub mod export;
#[cfg(CONFIG_IRQ_WORK)]
#[path = "sys/irq_work.rs"]
pub mod irq_work;
#[path = "sys/jump_label.rs"]
pub mod jump_label;
#[path = "sys/kthread.rs"]
pub mod kthread;
#[path = "sys/log.rs"]
pub mod log;
#[path = "kernel/mm.rs"]
pub mod mm;
#[path = "sys/module_param.rs"]
pub mod module_param;
#[path = "sys/parse.rs"]
pub mod parse;
#[path = "sys/procfs.rs"]
pub mod procfs;
#[path = "sys/sysctl.rs"]
pub mod sysctl;
#[path = "sys/sysfs.rs"]
pub mod sysfs;
#[path = "kernel/task.rs"]
pub mod task;
#[path = "sys/trace.rs"]
pub mod trace;

#[path = "sys/miscdevice.rs"]
pub mod miscdevice;

#[path = "kernel/workqueue.rs"]
pub mod workqueue;

#[path = "sync/static_rwsem.rs"]
mod static_rwsem;

#[path = "sync/irq_guard.rs"]
mod irq_guard;

#[path = "kernel/notifier.rs"]
pub mod notifier;
#[path = "driver/power_supply.rs"]
pub mod power_supply;
#[path = "sys/symbol.rs"]
pub mod symbol;

#[path = "sys/export_args.rs"]
mod export_args;

/// Byte-level views of plain data: [`FromBytes`](transmute::FromBytes) types can be filled
/// from any bytes (such as a user-space copy), [`AsBytes`](transmute::AsBytes) types can be
/// copied out as bytes.
pub mod transmute {
    pub use kernel::transmute::{
        AsBytes,
        FromBytes, //
    };
}

/// A `&'static CStr` literal checked at compile time: `c_str!("name")`.
pub use kernel::c_str;
pub use kernel::{
    pr_alert,
    pr_cont,
    pr_crit,
    pr_debug,
    pr_emerg,
    pr_err,
    pr_info,
    pr_notice,
    pr_warn, //
};
pub use kernel::{
    Module,
    ThisModule, //
};

// SPDX-License-Identifier: GPL-2.0

//! The `lunar` crate on 6.18.
//!
//! The modules that `lunar` has on both branches use the same source files as on 6.12: the
//! driver model (`device`, `device_id`, `devres`, `driver`, `io`, `irq`, `of`,
//! `platform`, `revocable`), `time`, `cpumask`, `vendor_hook`, `debugfs` (its file operations set
//! an owner), `firmware` (not built in 6.18's `kernel`), `i2c` and `pwm` (not in 6.18's
//! `kernel`), plus the shared procfs, sysfs, parameter/export, task/MM/cgroup/CPU, cpufreq and
//! kthread APIs, with incremental bindings and C helpers (`bindgen/v6_18/`, `csrc/common.c` and
//! `csrc/v6_18.c`). The lock types, `transmute`, `Module` and `ThisModule` are re-exported from
//! 6.18's `kernel` crate under the same paths. A module that uses `lunar::...` paths builds on both
//! branches from one source; `README.md` lists what still differs.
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
#[cfg(not(CONFIG_LUNAR_RUST_LUNAR))]
compile_error!("Missing kernel configuration for conditional compilation");

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
compile_error!("CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO has no 6.18 implementation yet");

#[path = "driver/clk.rs"]
pub mod clk;

#[path = "driver/regulator.rs"]
mod regulator_core;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
#[path = "driver/regulator/counted.rs"]
mod counted_regulator;

/// Regulator APIs and an owner for legacy counted control interfaces.
pub mod regulator {
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
    pub use super::counted_regulator::Consumer;
    pub use super::regulator_core::*;
}

#[path = "kernel/time.rs"]
pub mod time;

#[path = "kernel/cpumask.rs"]
pub mod cpumask;

#[path = "driver/device.rs"]
pub mod device;
#[path = "driver/device_id.rs"]
pub mod device_id;
#[path = "driver/devres.rs"]
pub mod devres;
#[path = "driver/driver.rs"]
pub mod driver;
#[path = "driver/io.rs"]
pub mod io;
#[path = "driver/irq.rs"]
pub mod irq;
#[path = "driver/of.rs"]
pub mod of;
#[path = "driver/platform.rs"]
pub mod platform;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
#[path = "driver/probe.rs"]
mod probe;
#[path = "driver/revocable.rs"]
pub mod revocable;

#[path = "driver/boxed.rs"]
mod boxed;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
#[path = "sys/chrdev.rs"]
pub mod chrdev;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
#[path = "driver/gpio.rs"]
pub mod gpio;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
#[path = "driver/platform_pm.rs"]
pub mod platform_pm;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
#[path = "driver/wake_irq.rs"]
pub mod wake_irq;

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
#[path = "sys/module_version.rs"]
#[doc(hidden)]
pub mod module_version;

#[path = "driver/device_tables.rs"]
mod device_tables;

/// Synchronisation primitives: the kernel crate's plus lunar's own (the same set as on 6.12).
pub mod sync {
    pub use super::global::{
        Global,
        GlobalGuard, //
    };
    pub use super::irq_guard::{
        IrqPreemptGuard,
        IrqSaveGuard,
        PreemptGuard, //
    };
    pub use super::irq_spin::IrqSaveSpinGuard;
    pub use super::raw_spin::{
        RawSpin,
        RawSpinGuard,
        RawSpinIrqGuard,
        RawSpinIrqOffGuard, //
    };
    pub use super::static_mutex::{
        StaticMutex,
        StaticMutexGuard, //
    };
    pub use super::static_rwsem::{
        RwsemGuard,
        StaticRwsem, //
    };
    pub use super::static_spin::StaticSpin;
    pub use super::static_wait::StaticWaitQueue;
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub use super::wait_queue::WaitQueue;
    pub use crate::boxed::completion;
    pub use kernel::static_lock_class;
    pub use kernel::sync::{
        aref,
        barrier,
        global_lock,
        new_condvar,
        new_mutex,
        new_spinlock,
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

    /// RCU: the kernel crate's read side plus lunar's write side (the same set as on 6.12).
    pub mod rcu {
        pub use super::super::rcu_ptr::{
            barrier,
            synchronize,
            Ptr, //
        };
        pub use kernel::sync::rcu::{
            read_lock,
            Guard, //
        };
    }
}

#[path = "sync/global.rs"]
mod global;
#[path = "sync/irq_spin.rs"]
mod irq_spin;
#[path = "sync/raw_spin.rs"]
mod raw_spin;
#[path = "sync/rcu_ptr.rs"]
mod rcu_ptr;
#[path = "sync/static_mutex.rs"]
mod static_mutex;
#[path = "sync/static_spin.rs"]
mod static_spin;
#[path = "sync/static_wait.rs"]
mod static_wait;

#[path = "prelude.rs"]
pub mod prelude;

#[path = "base/alloc.rs"]
pub mod alloc;
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
#[path = "kernel/binder.rs"]
pub mod binder;
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
#[path = "kernel/binder/v6_18.rs"]
mod binder_abi;
#[path = "../bindgen/v6_18/bindings.rs"]
pub mod bindings;
#[cfg(CONFIG_BLOCK)]
#[path = "block/mod.rs"]
pub mod block;
#[cfg(CONFIG_BLOCK)]
#[path = "block/v6_18.rs"]
mod block_abi;
#[path = "sync/c_owned.rs"]
pub mod c_owned;
#[path = "compat/v6_18.rs"]
mod compat;
#[path = "base/error.rs"]
pub mod error;
#[path = "base/ffi.rs"]
pub mod ffi;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_NETWORK)]
#[path = "net/genl.rs"]
pub mod genl;
#[path = "base/marker.rs"]
pub mod marker;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_NETWORK)]
#[path = "net/device.rs"]
pub mod netdev;
#[path = "net/netfilter.rs"]
pub mod netfilter;
#[path = "net/netlink.rs"]
pub mod netlink;
#[path = "base/raw.rs"]
pub mod raw;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_NETWORK)]
#[path = "net/skb.rs"]
pub mod skb;
#[path = "base/str.rs"]
pub mod str;
#[path = "base/uaccess.rs"]
pub mod uaccess;

#[path = "driver/debugfs.rs"]
pub mod debugfs;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
#[path = "driver/dma.rs"]
pub mod dma;
#[path = "driver/firmware.rs"]
pub mod firmware;
#[path = "driver/i2c.rs"]
pub mod i2c;
#[path = "driver/pwm.rs"]
pub mod pwm;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
#[path = "driver/spi.rs"]
pub mod spi;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
#[path = "sync/wait_queue.rs"]
mod wait_queue;

#[path = "sys/glue.rs"]
pub mod glue;
#[path = "sys/hooks.rs"]
pub mod hooks;
#[path = "sys/vendor_hook.rs"]
pub mod vendor_hook;

#[path = "kernel/cgroup.rs"]
pub mod cgroup;
#[path = "kernel/cpu.rs"]
pub mod cpu;
#[path = "kernel/cpufreq.rs"]
pub mod cpufreq;
#[path = "kernel/cpuhp.rs"]
pub mod cpuhp;
#[cfg(CONFIG_ENERGY_MODEL)]
#[path = "kernel/em.rs"]
pub mod em;
#[path = "sys/export.rs"]
pub mod export;
#[path = "sys/import.rs"]
mod import;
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
#[path = "kernel/sched.rs"]
pub mod sched;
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

#[cfg(CONFIG_INPUT)]
#[path = "sys/input.rs"]
pub mod input;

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

#[path = "kernel/eventfd.rs"]
pub mod eventfd;
#[path = "kernel/lru.rs"]
pub mod lru;

/// Byte-level views of plain data: [`FromBytes`](transmute::FromBytes) types can be filled
/// from any bytes (such as a user-space copy), [`AsBytes`](transmute::AsBytes) types can be
/// copied out as bytes.
pub mod transmute {
    pub use kernel::transmute::{
        AsBytes,
        FromBytes, //
    };
}

pub use kernel::{
    Module,
    ThisModule, //
};

#[path = "base/perm.rs"]
mod perm;

pub use perm::Perm;

pub use lunar_macros::{
    c_fn,
    c_trace,
    cgroup,
    chrdev_ops,
    cpuhp,
    debugfs,
    elevator_attrs,
    export,
    export_var,
    hook,
    i2c_device_table,
    impl_has_hr_timer,
    indirect_call,
    input_handler,
    ioctl_handler,
    ioctl_registrations,
    miscdevice,
    module,
    module_version,
    netlink,
    of_device_table,
    params,
    per_cpu,
    proc,
    static_key,
    sysctl,
    sysfs,
    trace_event,
    trace_system, //
};

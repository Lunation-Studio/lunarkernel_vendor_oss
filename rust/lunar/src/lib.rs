// SPDX-License-Identifier: GPL-2.0

//! The `lunar` crate.
//!
//! LunarKernel abstractions for Rust modules that the `kernel` crate of this branch does not
//! have yet. The crate is built into vmlinux next to `kernel` (vendor feature `rust/lunar`) and
//! does not change `kernel`, `bindings`, `uapi` or `macros`, so modules that only use `kernel`
//! (such as the stock `rust_binder.ko`) keep loading.
//!
//! Most of the code is ported from the `kernel` crate of a newer ACK branch; every ported file
//! names its source. The API follows that branch, so that one module source builds on both.
//!
//! A module opts in with `rustflags-y += --extern lunar` in its Makefile. A module that references
//! an export of this crate only loads on LunarKernel; one that only instantiates its generics and
//! macros has no such dependency.

#![no_std]
#![feature(arbitrary_self_types)]
#![feature(allow_internal_unsafe)]
#![feature(allow_internal_unstable)]
#![expect(
    internal_features,
    reason = "the lunar macros need allow_internal_unsafe and allow_internal_unstable"
)]
#![warn(clippy::undocumented_unsafe_blocks)]
#![feature(asm_goto)]
#![feature(cfi_encoding)]
#![feature(const_maybe_uninit_as_mut_ptr)]
#![feature(const_mut_refs)]
#![feature(const_ptr_write)]
#![feature(const_refs_to_cell)]
#![feature(const_refs_to_static)]
#![feature(inline_const)]
#![feature(lint_reasons)]

// Ensure conditional compilation based on the kernel configuration works.
#[cfg(not(CONFIG_LUNAR_RUST_LUNAR))]
compile_error!("Missing kernel configuration for conditional compilation");

#[expect(
    unused_extern_crates,
    reason = "lets macros refer to ::lunar inside this crate, which none does yet"
)]
extern crate self as lunar;

#[path = "base/alloc.rs"]
pub mod alloc;
#[cfg(CONFIG_ARM64)]
#[path = "sys/arm64.rs"]
mod arm64;
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
#[path = "kernel/binder.rs"]
pub mod binder;
#[cfg(CONFIG_ANDROID_BINDER_IPC)]
#[path = "kernel/binder/v6_12.rs"]
mod binder_abi;
#[path = "../bindgen/v6_12/bindings.rs"]
pub mod bindings;
#[cfg(CONFIG_BLOCK)]
#[path = "block/mod.rs"]
pub mod block;
#[cfg(CONFIG_BLOCK)]
#[path = "block/v6_12.rs"]
mod block_abi;
#[path = "driver/boxed.rs"]
mod boxed;
#[path = "sync/c_owned.rs"]
pub mod c_owned;
#[path = "kernel/cgroup.rs"]
pub mod cgroup;
#[path = "driver/clk.rs"]
pub mod clk;
#[path = "compat/v6_12.rs"]
mod compat;
#[path = "kernel/cpu.rs"]
pub mod cpu;
#[path = "kernel/cpufreq.rs"]
pub mod cpufreq;
#[path = "kernel/cpuhp.rs"]
pub mod cpuhp;
#[path = "kernel/cpumask.rs"]
pub mod cpumask;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
#[path = "crypto/crypto.rs"]
pub mod crypto;
#[path = "driver/debugfs.rs"]
pub mod debugfs;
#[path = "driver/device.rs"]
pub mod device;
#[path = "driver/device_id.rs"]
pub mod device_id;
#[path = "driver/device_tables.rs"]
mod device_tables;
#[path = "driver/devres.rs"]
pub mod devres;
#[path = "driver/driver.rs"]
pub mod driver;
#[cfg(CONFIG_ENERGY_MODEL)]
#[path = "kernel/em.rs"]
pub mod em;
#[path = "base/error.rs"]
pub mod error;
#[path = "sys/export.rs"]
pub mod export;
#[path = "base/ffi.rs"]
pub mod ffi;
#[path = "driver/firmware.rs"]
pub mod firmware;
#[path = "sys/glue.rs"]
pub mod glue;
#[path = "sys/hooks.rs"]
pub mod hooks;
#[path = "driver/i2c.rs"]
pub mod i2c;
#[path = "sys/import.rs"]
mod import;
#[path = "driver/io.rs"]
pub mod io;
#[path = "driver/irq.rs"]
pub mod irq;
#[cfg(CONFIG_IRQ_WORK)]
#[path = "sys/irq_work.rs"]
pub mod irq_work;
#[path = "sys/jump_label.rs"]
pub mod jump_label;
#[path = "sys/kthread.rs"]
pub mod kthread;
#[path = "sys/log.rs"]
pub mod log;
#[path = "base/marker.rs"]
pub mod marker;
#[path = "kernel/mm.rs"]
pub mod mm;
#[path = "sys/module.rs"]
pub mod module;
#[path = "sys/module_param.rs"]
pub mod module_param;
#[path = "sys/module_version.rs"]
#[doc(hidden)]
pub mod module_version;
#[path = "driver/of.rs"]
pub mod of;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
#[path = "kernel/page.rs"]
mod page;
#[path = "sys/parse.rs"]
pub mod parse;
#[path = "driver/platform.rs"]
pub mod platform;
pub mod prelude;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
#[path = "driver/probe.rs"]
mod probe;
#[path = "sys/procfs.rs"]
pub mod procfs;
#[path = "driver/pwm.rs"]
pub mod pwm;
#[path = "base/raw.rs"]
pub mod raw;
#[path = "driver/regulator.rs"]
pub mod regulator;
#[path = "driver/revocable.rs"]
pub mod revocable;
#[path = "kernel/sched.rs"]
pub mod sched;
#[path = "base/str.rs"]
pub mod str;
pub mod sync;
#[path = "sys/sysctl.rs"]
pub mod sysctl;
#[path = "sys/sysfs.rs"]
pub mod sysfs;
#[path = "kernel/task.rs"]
pub mod task;
#[path = "kernel/time.rs"]
pub mod time;
#[path = "sys/trace.rs"]
pub mod trace;
#[path = "base/uaccess.rs"]
pub mod uaccess;
#[path = "sys/vendor_hook.rs"]
pub mod vendor_hook;

/// Prefix to appear before log messages printed from within the `lunar` crate.
const __LOG_PREFIX: &[u8] = b"rust_lunar\0";

/// `module!` with 6.18's keys, so one module source builds on 6.12 and 6.18.
///
/// 6.12's `module!` takes `author: "..."`, 6.18's takes `authors: [...]`. This accepts
/// `authors: [...]` and passes the first one on as `author`; anything else goes through as is.
/// The shared `module!` frontend also handles optional final restricted registrations.
///
/// ```ignore
/// lunar::module! {
///     type: MyModule,
///     name: "my_module",
///     authors: ["LunarKernel Developers"],
///     description: "...",
///     license: "GPL",
/// }
/// ```
#[macro_export]
macro_rules! __lunar_module_native {
    // `tt`, not `ty`/`literal`: 6.12's `module!` only accepts a plain identifier and plain string
    // literals, not the invisible groups that those fragments become.
    (
        type: $type:tt,
        name: $name:tt,
        authors: [$author:tt $(, $more_authors:tt)* $(,)?],
        $($f:tt)*
    ) => {
        ::kernel::prelude::module! {
            type: $type,
            name: $name,
            author: $author,
            $($f)*
        }
    };
    ($($f:tt)*) => {
        ::kernel::prelude::module! { $($f)* }
    };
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
        $($a)*
    };
}

/// The module metadata of `module!` with `permanent: true`; 6.12's kernel has none.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_module_metadata {
    ($type:tt, $name:literal) => {};
}

#[path = "sys/miscdevice.rs"]
pub mod miscdevice;

#[cfg(CONFIG_INPUT)]
#[path = "sys/input.rs"]
pub mod input;

#[path = "kernel/workqueue.rs"]
pub mod workqueue;

#[path = "kernel/notifier.rs"]
pub mod notifier;
#[path = "driver/power_supply.rs"]
pub mod power_supply;
#[path = "sys/symbol.rs"]
pub mod symbol;

#[path = "net/netlink.rs"]
pub mod netlink;

#[path = "net/netfilter.rs"]
pub mod netfilter;

#[path = "sys/export_args.rs"]
mod export_args;

#[path = "kernel/eventfd.rs"]
pub mod eventfd;
#[path = "kernel/lru.rs"]
pub mod lru;
#[path = "kernel/lru_v6_12.rs"]
mod lru_v6_12;
#[path = "kernel/page_cache_v6_12.rs"]
pub mod page_cache;

/// Byte-level views of plain data: [`FromBytes`](transmute::FromBytes) types can be filled
/// from any bytes (such as a user-space copy), [`AsBytes`](transmute::AsBytes) types can be
/// copied out as bytes.
pub mod transmute {
    pub use kernel::types::{
        AsBytes,
        FromBytes, //
    };
}

/// A `&'static CStr` literal checked at compile time: `c"name"`.
pub use kernel::c_str;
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

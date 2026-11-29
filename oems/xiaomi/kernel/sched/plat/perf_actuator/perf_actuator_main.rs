// SPDX-License-Identifier: GPL-2.0
//! Stock performance and FBT ioctl registries, with native misc devices and C exports.
#![forbid(unsafe_code)]
use kernel::c_str;
use lunar::ffi::c_long;
use lunar::{
    miscdevice::{
        ForeignHandler as Handler,
        Ioctl,
        Registry,
        UserArg, //
    },
    prelude::*, //
};

lunar::module! {
    type: Feature,
    name: "perf_actuator",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi perf_actuator compatibility implementation",
    license: "GPL",
}

// 43 command slots, as in OS4.0.6.0; they bound register, unregister and dispatch.
static PERF: Registry<43> = Registry::new();
static FBT: Registry<12> = Registry::new();

struct Perf;

struct Fbt;

static PERF_DATA: Perf = Perf;
static FBT_DATA: Fbt = Fbt;

lunar::miscdevice! { static PERF_DEVICE: Perf = &PERF_DATA; }

lunar::miscdevice! { static FBT_DEVICE: Fbt = &FBT_DATA; }

// Retain the shared registry's C ABI and both original ioctl identities in the artifact.
lunar::indirect_call! {
    static PERF_CALL;
    caller: "lunar_perf_ioctl_indirect";
    reference: "lunar_rust_helper_perf_ioctl_type";
    logical: "perf_actuator_ioctl";
}

lunar::indirect_call! {
    static FBT_CALL;
    caller: "lunar_perf_ioctl_indirect";
    reference: "lunar_rust_helper_perf_ioctl_type";
    logical: "xr_fbt_ioctl";
}

struct Feature {
    _perf: lunar::miscdevice::Registration<Perf>,
    _fbt: lunar::miscdevice::Registration<Fbt>,
}

impl kernel::Module for Feature {
    fn init(_: &'static ThisModule) -> Result<Self> {
        PERF.init(c_str!("table_sem"))?;
        FBT.init(c_str!("fbt_sem"))?;
        let perf = PERF_DEVICE
            .register(c_str!("xr_perf_actuator"))
            .inspect_err(|_| {
                lunar::pr_raw!(info, "perf_actuator: perf_actuator: init failed!\n");
            })?;
        lunar::pr_raw!(info, "perf_actuator: perf_actuator: init success!\n");
        let fbt = FBT_DEVICE.register(c_str!("xr_fbt"))?;
        Ok(Self {
            _perf: perf,
            _fbt: fbt,
        })
    }
}

impl Ioctl for Perf {
    fn ioctl(&self, cmd: u32, arg: UserArg) -> c_long {
        let idx = cmd & 255;
        lunar::pr_raw!(
            info,
            "perf_actuator: perf_actuator: perf_actuator_ioctl idx {}\n",
            idx
        );
        if arg.is_null() {
            lunar::pr_raw!(err, "perf_actuator: perf_actuator: invalid user uarg\n");
            return EINVAL.to_errno() as c_long;
        }
        let magic = (cmd >> 8) & 255;
        if magic != 0x78 {
            lunar::pr_raw!(
                err,
                "perf_actuator: perf_actuator: invalid magic {}\n",
                magic
            );
            return EINVAL.to_errno() as c_long;
        }
        // Reject indices from 43 up; 42 is valid, as in OS4.0.6.0.
        if idx >= 43 {
            lunar::pr_raw!(
                err,
                // The message names the same limit, 43.
                "perf_actuator: perf_actuator: invalid cmd, {} > 43\n",
                idx
            );
            return ERANGE.to_errno() as c_long;
        }
        match PERF.call(cmd, arg) {
            Ok(ret) => ret as c_long,
            Err(error) => {
                lunar::pr_raw!(
                    err,
                    "perf_actuator: perf_actuator: idx {}, cmd {} not match or not registered!\n",
                    idx,
                    cmd as i32
                );
                error.to_errno() as c_long
            }
        }
    }
}

impl Ioctl for Fbt {
    fn ioctl(&self, cmd: u32, arg: UserArg) -> c_long {
        if arg.is_null() {
            lunar::pr_raw!(err, "xr_fbt: xr_fbt: invalid user uarg\n");
            return EINVAL.to_errno() as c_long;
        }
        let magic = (cmd >> 8) & 255;
        if magic != 0x78 {
            lunar::pr_raw!(err, "xr_fbt: xr_fbt: invalid magic {}\n", magic);
            return EINVAL.to_errno() as c_long;
        }
        let idx = cmd & 255;
        if idx >= 12 {
            lunar::pr_raw!(err, "xr_fbt: xr_fbt: invalid cmd, {} > 12\n", idx);
            return ERANGE.to_errno() as c_long;
        }
        match FBT.call(cmd, arg) {
            Ok(ret) => ret as c_long,
            Err(error) => {
                lunar::pr_raw!(err, "xr_fbt: xr_fbt: cmd not match or not registered!\n");
                error.to_errno() as c_long
            }
        }
    }
}

lunar::export! {
    #[gpl]
    c: "int register_perf_actuator(unsigned int cmd, PERF_ACTUATOR_FUNC func)",
    fn register_perf_actuator(cmd: u32, func: Handler) -> i32 => on_register_perf_actuator;
}

fn on_register_perf_actuator(cmd: u32, func: Handler) -> i32 {
    // Accept low-byte command indices up to 42, as in OS4.0.6.0.
    if !Registry::<43>::valid(cmd) || func.is_null() {
        lunar::log::perf_invalid_callback(
            cmd,
            func.as_raw()
                .map_or(core::ptr::null_mut(), |f| f as *mut lunar::ffi::c_void),
        );
        return EINVAL.to_errno();
    }
    match PERF.register(cmd, func) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_raw!(
                    err,
                    "perf_actuator: perf_actuator: register {} conflict\n",
                    cmd
                );
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

lunar::export! {
    #[gpl]
    c: "int unregister_perf_actuator(unsigned int cmd)",
    fn unregister_perf_actuator(cmd: u32) -> i32 => on_unregister_perf_actuator;
}

fn on_unregister_perf_actuator(cmd: u32) -> i32 {
    match PERF.unregister(cmd) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_raw!(
                    err,
                    "perf_actuator: perf_actuator: unregister {} conflict\n",
                    cmd
                );
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

lunar::export! {
    #[gpl]
    c: "int register_xr_fbt(unsigned int cmd, XR_FBT_FUNC func)",
    fn register_xr_fbt(cmd: u32, func: Handler) -> i32 => on_register_xr_fbt;
}

fn on_register_xr_fbt(cmd: u32, func: Handler) -> i32 {
    match FBT.register(cmd, func) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_raw!(err, "xr_fbt: xr_fbt: register {} conflict\n", cmd);
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

lunar::export! {
    #[gpl]
    c: "int unregister_xr_fbt(unsigned int cmd)",
    fn unregister_xr_fbt(cmd: u32) -> i32 => on_unregister_xr_fbt;
}

fn on_unregister_xr_fbt(cmd: u32) -> i32 {
    match FBT.unregister(cmd) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_raw!(err, "xr_fbt: xr_fbt: unregister {} conflict\n", cmd);
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

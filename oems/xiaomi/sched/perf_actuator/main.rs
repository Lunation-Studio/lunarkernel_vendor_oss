// SPDX-License-Identifier: GPL-2.0
//! Stock performance and FBT ioctl registries, with native misc devices and C exports.
#![forbid(unsafe_code)]

use lunar::ffi::c_long;

use lunar::{
    miscdevice::{
        ForeignHandler as Handler,
        Registry,
        UserArg, //
    },
    prelude::*, //
};

mod ffi;

lunar::export_headers!(
    "linux/fs.h",
    "linux/miscdevice.h",
    "linux/module.h",
    "linux/rwsem.h",
    "lunar/xiaomi/perf_actuator.h",
);

lunar::module! {
    type: Feature,
    name: "perf_actuator",
    description: "Xiaomi perf_actuator compatibility implementation",
    log_prefix: none,
}

// 43 command slots, as in OS4.0.6.0; they bound register, unregister and dispatch.
static PERF: Registry<43> = Registry::new();

static FBT: Registry<12> = Registry::new();

fn perf_ioctl(cmd: u32, arg: UserArg) -> Result<c_long> {
    let idx = cmd & 255;
    lunar::pr_info!(
        "perf_actuator: perf_actuator: perf_actuator_ioctl idx {}\n",
        idx
    );
    if arg.is_null() {
        lunar::pr_err!("perf_actuator: perf_actuator: invalid user uarg\n");
        return Err(EINVAL);
    }
    let magic = (cmd >> 8) & 255;
    if magic != 0x78 {
        lunar::pr_err!("perf_actuator: perf_actuator: invalid magic {}\n", magic);
        return Err(EINVAL);
    }
    // Reject indices from 43 up; 42 is valid, as in OS4.0.6.0.
    if idx >= 43 {
        lunar::pr_err!(
            // The message names the same limit, 43.
            "perf_actuator: perf_actuator: invalid cmd, {} > 43\n",
            idx
        );
        return Err(ERANGE);
    }
    Ok(match PERF.call(cmd, arg) {
        Ok(ret) => ret as c_long,
        Err(error) => {
            lunar::pr_err!(
                "perf_actuator: perf_actuator: idx {}, cmd {} not match or not registered!\n",
                idx,
                cmd as i32
            );
            error.to_errno() as c_long
        }
    })
}

fn fbt_ioctl(cmd: u32, arg: UserArg) -> Result<c_long> {
    if arg.is_null() {
        lunar::pr_err!("xr_fbt: xr_fbt: invalid user uarg\n");
        return Err(EINVAL);
    }
    let magic = (cmd >> 8) & 255;
    if magic != 0x78 {
        lunar::pr_err!("xr_fbt: xr_fbt: invalid magic {}\n", magic);
        return Err(EINVAL);
    }
    let idx = cmd & 255;
    if idx >= 12 {
        lunar::pr_err!("xr_fbt: xr_fbt: invalid cmd, {} > 12\n", idx);
        return Err(ERANGE);
    }
    Ok(match FBT.call(cmd, arg) {
        Ok(ret) => ret as c_long,
        Err(error) => {
            lunar::pr_err!("xr_fbt: xr_fbt: cmd not match or not registered!\n");
            error.to_errno() as c_long
        }
    })
}

#[lunar::export(gpl)]
fn register_perf_actuator(cmd: u32, #[c_type = "PERF_ACTUATOR_FUNC"] func: Handler) -> i32 {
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
                lunar::pr_err!("perf_actuator: perf_actuator: register {} conflict\n", cmd);
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

#[lunar::export(gpl)]
fn unregister_perf_actuator(cmd: u32) -> i32 {
    match PERF.unregister(cmd) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_err!(
                    "perf_actuator: perf_actuator: unregister {} conflict\n",
                    cmd
                );
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

#[lunar::export(gpl)]
fn register_xr_fbt(cmd: u32, #[c_type = "XR_FBT_FUNC"] func: Handler) -> i32 {
    match FBT.register(cmd, func) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_err!("xr_fbt: xr_fbt: register {} conflict\n", cmd);
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

#[lunar::export(gpl)]
fn unregister_xr_fbt(cmd: u32) -> i32 {
    match FBT.unregister(cmd) {
        Ok(conflict) => {
            if conflict {
                lunar::pr_err!("xr_fbt: xr_fbt: unregister {} conflict\n", cmd);
            }
            0
        }
        Err(error) => error.to_errno(),
    }
}

lunar::miscdevice! {
    PERF_DEVICE {
        name: xr_perf_actuator,
        ioctl: perf_ioctl,
    },
}

// Retain the shared registry's C ABI and both original ioctl identities in the artifact.
lunar::indirect_call! {
    PERF_CALL {
        caller: c"lunar_perf_ioctl_indirect",
        reference: c"lunar_rust_helper_perf_ioctl_type",
        logical: c"perf_actuator_ioctl",
    },
}

lunar::miscdevice! {
    FBT_DEVICE {
        name: xr_fbt,
        ioctl: fbt_ioctl,
    },
}

lunar::indirect_call! {
    FBT_CALL {
        caller: c"lunar_perf_ioctl_indirect",
        reference: c"lunar_rust_helper_perf_ioctl_type",
        logical: c"xr_fbt_ioctl",
    },
}

struct Feature {
    _perf: lunar::miscdevice::Registration,
    _fbt: lunar::miscdevice::Registration,
}

impl lunar::Module for Feature {
    fn init(_: &'static ThisModule) -> Result<Self> {
        PERF.init(c"table_sem")?;
        FBT.init(c"fbt_sem")?;
        let perf = PERF_DEVICE.register().inspect_err(|_| {
            lunar::pr_info!("perf_actuator: perf_actuator: init failed!\n");
        })?;
        lunar::pr_info!("perf_actuator: perf_actuator: init success!\n");
        let fbt = FBT_DEVICE.register()?;
        Ok(Self {
            _perf: perf,
            _fbt: fbt,
        })
    }
}

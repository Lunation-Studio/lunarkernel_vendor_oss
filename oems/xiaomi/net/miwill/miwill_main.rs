// SPDX-License-Identifier: GPL-2.0-only

//! MiWiLL link and embedded application flow monitor.

#![deny(unsafe_code)]

mod ffi;
mod mode;
mod protocol;
mod state;
mod tracker;

use lunar::prelude::*;

lunar::module! {
    type: Miwill,
    name: "miwill",
    authors: ["LunarKernel Developers"],
    description: "driver for MiWiLL-capable device",
    license: "GPL v2",
    alias: ["rtnl-link-miwill"],
}

struct Miwill {
    _driver: ffi::Driver,
}

impl Module for Miwill {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _driver: ffi::Driver::start()?,
        })
    }
}

fn string(data: Option<&[u8]>) -> Result<Option<[u8; 16]>> {
    let Some(data) = data else { return Ok(None) };
    let bytes = data.split(|byte| *byte == 0).next().unwrap_or_default();
    if bytes.is_empty() || bytes.len() >= 16 {
        return Err(EINVAL);
    }
    let mut name = [0; 16];
    name[..bytes.len()].copy_from_slice(bytes);
    Ok(Some(name))
}

fn set_options<'a>(
    attrs: [Option<&[u8]>; 6],
    lookup: impl FnOnce(&[u8; 16]) -> Option<ffi::Device<'a>>,
) -> Result {
    let [name, enable, mode, gateway, first, second] = attrs;
    let name = string(name)?.ok_or(EPERM)?;
    let enable = match enable {
        Some([value]) if *value != 255 => Some(*value != 0),
        Some([_]) | None => None,
        _ => return Err(EINVAL),
    };
    let mode = string(mode)?;
    let first = string(first)?;
    let second = string(second)?;
    let gateway: Option<&[u8; 6]> = gateway
        .map(|data| data.try_into().map_err(|_| EINVAL))
        .transpose()?;
    let device = lookup(&name).ok_or(EPERM)?;
    let mut result = Ok(());
    if let Some(enabled) = enable {
        result = device.enable(enabled);
        if !enabled {
            return result;
        }
    }
    if let Some(mode) = mode {
        result = device.mode(&mode);
    }
    if let Some(name) = first {
        if let Some(address) = gateway {
            device.gateway(address);
        }
        result = device.attach(&name, 1);
    }
    if let Some(name) = second {
        result = device.attach(&name, 2);
    }
    result
}

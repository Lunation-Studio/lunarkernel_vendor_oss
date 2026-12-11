// SPDX-License-Identifier: GPL-2.0
//! The xpu_upper_level_limit command: the upper cooling level of a thermal zone's instances.

use lunar::{
    parse::Input,
    prelude::*,
    str::CStr, //
};

use crate::ffi;

pub(crate) fn xpu_limit(input: &Input) -> Result {
    let bytes = input.bytes();
    if !bytes.windows(5).any(|s| s == b"gpuss") && !bytes.windows(6).any(|s| s == b"nsphmx") {
        return Ok(());
    }
    if bytes
        .split(|b| matches!(*b, b' ' | b'\t'..=b'\r'))
        .filter(|s| !s.is_empty())
        .take(2)
        .any(|s| s.len() >= 64)
    {
        return Err(EINVAL);
    }
    let (mut zone, mut device, mut level) = ([0; 64], [0; 64], 0);
    if lunar::parse::sscanf_xpu(input.cstr(), &mut zone, &mut device, &mut level) != 3 {
        pr_err!("xpu_upper_level_limit_store, input param error, can not prase xpu param\n");
        return Err(EINVAL);
    }
    let zone_end = zone.iter().position(|&c| c == 0).ok_or(EINVAL)?;
    let device_end = device.iter().position(|&c| c == 0).ok_or(EINVAL)?;
    let zone = CStr::from_bytes_with_nul(&zone[..=zone_end]).map_err(|_| EINVAL)?;
    let device = CStr::from_bytes_with_nul(&device[..=device_end]).map_err(|_| EINVAL)?;
    if ffi::xpu_limit(zone, device, level).is_err() {
        pr_err!("Unable to get thermal zone to set level\n");
    }
    Ok(())
}

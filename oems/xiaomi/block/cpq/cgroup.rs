// SPDX-License-Identifier: GPL-2.0
//! CPQ levels of block cgroups: the per-cgroup default, the per-device override and the
//! background check of the current task's cpuset.

use core::sync::atomic::{
    AtomicU32,
    Ordering::Relaxed, //
};

use lunar::prelude::*;

use crate::{
    ffi,
    DEFAULT, //
};

/// The level state of one block cgroup (its policy data).
pub(crate) struct Cgroup {
    level: AtomicU32,
}

impl Cgroup {
    pub(crate) fn new() -> Self {
        Self {
            level: AtomicU32::new(DEFAULT),
        }
    }

    /// The default level of the cgroup's devices.
    pub(crate) fn level(&self) -> u32 {
        self.level.load(Relaxed)
    }

    pub(crate) fn set_level(&self, level: u32) {
        self.level.store(level, Relaxed);
    }
}

/// The level state of one cgroup on one device (its blkg policy data).
pub(crate) struct Group {
    device: AtomicU32,
    effective: AtomicU32,
}

impl Group {
    pub(crate) fn new() -> Self {
        Self {
            device: AtomicU32::new(DEFAULT),
            effective: AtomicU32::new(DEFAULT),
        }
    }

    /// The level of the cgroup's requests on this device.
    pub(crate) fn effective(&self) -> u32 {
        self.effective.load(Relaxed)
    }

    /// The device override, or `None` when the device takes the cgroup default.
    pub(crate) fn device(&self) -> Option<u32> {
        let device = self.device.load(Relaxed);
        if device == DEFAULT {
            None
        } else {
            Some(device)
        }
    }

    /// Initializes a new group from the cgroup's name or, without a name, its default; a name
    /// also sets the default of `cgroup`.
    pub(crate) fn init(&self, cgroup: Option<&Cgroup>, name: Option<&lunar::str::CStr>) {
        let level = match name {
            Some(name) => name_level(name),
            None => cgroup.map_or(DEFAULT, Cgroup::level),
        };
        self.effective.store(level, Relaxed);
        if name.is_some() {
            if let Some(cgroup) = cgroup {
                cgroup.set_level(level);
            }
        }
        self.device.store(DEFAULT, Relaxed);
    }

    /// Takes a new cgroup default, dropping the device override.
    pub(crate) fn reset(&self, level: u32) {
        self.device.store(DEFAULT, Relaxed);
        self.effective.store(level, Relaxed);
    }

    /// Sets the device override; `DEFAULT` keeps the effective level.
    pub(crate) fn set_device(&self, value: u64) -> Result {
        if value >= 6 {
            return Err(ERANGE);
        }
        self.device.store(value as u32, Relaxed);
        let effective = if value == DEFAULT.into() {
            self.effective.load(Relaxed)
        } else {
            value as u32
        };
        self.effective.store(effective & 0xffff, Relaxed);
        Ok(())
    }
}

/// A cgroup default written to `cpq.level`.
pub(crate) fn default_level(value: u64) -> Result<u32> {
    if value > 4 {
        return Err(ERANGE);
    }
    Ok(value as u32)
}

/// The level that a cgroup's name gives it.
pub(crate) fn name_level(name: &lunar::str::CStr) -> u32 {
    match name.to_bytes() {
        b"vip" => 0,
        b"hipri" => 1,
        b"lowpri" => 3,
        b"limit" => 4,
        _ => DEFAULT,
    }
}

fn stock_background() -> bool {
    if let Some(matched) = lunar::cgroup::current_cpuset_name_matches(c"background", false) {
        return matched;
    }
    let mut name = [0; 11];
    !ffi::cpuset_name(&mut name) || &name == b"background\0"
}

/// Whether the current task counts as background: the stock check, or what `bg_source` selects.
pub(crate) fn background() -> bool {
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    {
        crate::bg::background(stock_background)
    }
    #[cfg(not(CONFIG_LUNAR_CORE_CTX))]
    {
        stock_background()
    }
}

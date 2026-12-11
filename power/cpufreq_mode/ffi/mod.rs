// SPDX-License-Identifier: GPL-2.0

//! Kernel configuration values of the feature, from the kernel's bindings.

use lunar::bindings;

/// `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT`: the boot value of `powersave_cap_pct`.
pub(crate) const DEFAULT_CAP_PCT: u32 = bindings::CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT;

/// `CONFIG_NR_CPUS`.
pub(crate) const NR_CPUS: usize = bindings::CONFIG_NR_CPUS as usize;

// SPDX-License-Identifier: GPL-2.0-only

//! Temporary frequency constraints for a powersave boot.
#![deny(unsafe_code)]

use crate::ffi::midpoint::{
    self as platform,
    Governor,
    MIDPOINT_FREQ,
    QOS_TIMEOUT_MS, //
};

const NO_TIMEOUT: i32 = -1;
const RETRY_MS: u32 = 500;

pub(crate) fn remove_minimum() {
    for cpu in platform::possible_cpus() {
        platform::remove_minimum(cpu);
    }
    platform::info(format_args!("Removed midpoint min qos.\n"));
}

pub(crate) fn init() {
    #[cfg(CONFIG_LUNAR_QCOM_SCHED_WALT_OEM_HOOKS)]
    {
        let (project, frequency) = platform::boot_midpoint_frequency();
        platform::error(format_args!(
            "midpoint_init: This hardware is {}, midpoint is loading...\n",
            project as i32
        ));
        if let Some(freq) = frequency {
            MIDPOINT_FREQ.set(freq);
            platform::error(format_args!(
                "midpoint_init: It's hardware: {} boot, midpoint freq = {}\n",
                project as i32,
                MIDPOINT_FREQ.get()
            ));
        }
    }

    for cpu in platform::possible_cpus() {
        let id = cpu.id();
        let policy = loop {
            if let Some(policy) = platform::Policy::get(cpu) {
                match policy.governor() {
                    Governor::Powersave => {
                        platform::error(format_args!(
                            "midpoint_init: Cpufreq policy is powersave for cpu {}\n",
                            id
                        ));
                        break policy;
                    }
                    Governor::Other => {
                        platform::error(format_args!(
                            "midpoint_init: It's normal boot for cpu {}\n",
                            id
                        ));
                        policy.keep_reference();
                        return;
                    }
                    Governor::Missing => policy.keep_reference(),
                }
            }
            platform::error(format_args!(
                "midpoint_init: Cpufreq policy not found for cpu {}\n",
                id
            ));
            platform::sleep_ms(RETRY_MS);
        };

        while policy.add_maximum(cpu, MIDPOINT_FREQ.get()) < 0 {
            platform::error(format_args!(
                "midpoint_init: Failed to set max freq on cpu = {}\n",
                id
            ));
            platform::sleep_ms(RETRY_MS);
        }
        while policy.add_minimum(cpu, MIDPOINT_FREQ.get()) < 0 {
            platform::error(format_args!(
                "midpoint_init: Failed to set min freq on cpu = {}\n",
                id
            ));
            platform::sleep_ms(RETRY_MS);
        }
        drop(policy);
        platform::error(format_args!(
            "midpoint_init: Put midpoint freq = {} on cpu = {}\n",
            MIDPOINT_FREQ.get(),
            id
        ));
    }

    if QOS_TIMEOUT_MS.get() != NO_TIMEOUT {
        platform::schedule_removal(QOS_TIMEOUT_MS.get() as u32);
    }
    platform::info(format_args!(
        "Added midpoint qos with freq = {} qos_timeout_ms={}.\n",
        MIDPOINT_FREQ.get(),
        QOS_TIMEOUT_MS.get()
    ));
}

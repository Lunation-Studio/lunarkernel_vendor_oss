// SPDX-License-Identifier: GPL-2.0

//! Audited power trace events.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_power {
    // r73 drivers/cpufreq/cpufreq.c:392 (cpufreq_notify_transition, after a transition, once
    // for each CPU of policy->cpus) and :2206 (cpufreq_driver_fast_switch, scheduler context,
    // the same loop); r66 :351 and :2240. The probe runs in any context, interrupts possibly
    // disabled and, from fast switch, under the runqueue's raw spinlock: only non-sleeping,
    // IRQ-safe work. A spinlock_t there is raw on non-RT kernels, but lockdep's wait-context
    // check (PROVE_RAW_LOCK_NESTING) reports it.
    (cpu_frequency, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $frequency:ident, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: both arguments are integers passed by value.
            unsafe; [$($meta),*] $vis struct $name; normal cpu_frequency as $id;
            data: $data: $data_ty;
            iterator: __traceiter_cpu_frequency; tracepoint: __tracepoint_cpu_frequency;
            raw: ($frequency: $crate::ffi::c_uint, $cpu: $crate::ffi::c_uint);
            safe: ($frequency: u32, $cpu: u32);
            valid: true; convert: ($frequency, $cpu); body: $body
        }
    };
    // r73 include/trace/events/power.h:174 (struct cpufreq_policy *policy). r73
    // drivers/cpufreq/cpufreq.c:2679 calls it from cpufreq_set_policy(), after the new limits
    // are set, in process context with the policy's semaphore held for writing. The probe runs
    // with preemption disabled: no sleeping, and no PolicyRef query (it takes the semaphore).
    (cpu_frequency_limits, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $policy:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: CPUFreq keeps the policy allocated for the call.
            unsafe; [$($meta),*] $vis struct $name; normal cpu_frequency_limits as $id;
            data: $data: $data_ty;
            iterator: __traceiter_cpu_frequency_limits;
            tracepoint: __tracepoint_cpu_frequency_limits;
            raw: ($policy: *mut $crate::bindings::cpufreq_policy);
            safe: ($policy: &$crate::cpufreq::Policy<'_>);
            valid: !$policy.is_null();
            convert: (&$crate::cpufreq::Policy::from_raw($policy)); body: $body
        }
    };
}

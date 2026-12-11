// SPDX-License-Identifier: GPL-2.0

//! Audited CPU idle hooks (drivers/cpuidle/cpuidle.c), for r73.
//!
//! Both run in the idle task of the CPU that `dev` belongs to, from cpuidle_enter_state(), which
//! cpuidle_enter() (cpuidle.c:398) and the coupled idle code (coupled.c:481, :529, :590) call
//! with IRQs off. The probe also runs with preemption off. lunar has no cpuidle_device view, so
//! `dev` stays raw; the device stays registered while its CPU idles. Do not sleep, take a lock
//! that a non-idle path holds for long, or wake tasks.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_cpuidle {
    // r73 drivers/cpuidle/cpuidle.c:228, before the state is entered and while RCU is still
    // watching. state is cpuidle_enter_state()'s index parameter, the governor's choice; C
    // returns a negative value, otherwise indexes drv->states[] with it unchecked
    // (cpuidle.c:231), so the hook gets the governor's choice by value and cannot change it.
    (android_vh_cpu_idle_enter, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $state:ident, $dev:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: an initialized state read once; dev passed through.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_cpu_idle_enter as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_cpu_idle_enter; tracepoint: __tracepoint_android_vh_cpu_idle_enter;
            raw: ($state: *mut $crate::ffi::c_int, $dev: *mut $crate::bindings::cpuidle_device);
            safe: ($state: $crate::ffi::c_int, $dev: *mut $crate::bindings::cpuidle_device);
            valid: !$state.is_null();
            convert: (*$state, $dev); body: $body
        }
    };
    // r73 cpuidle.c:290, after the CPU left the state; state is the index the driver reports.
    (android_vh_cpu_idle_exit, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $state:ident, $dev:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a scalar and a pointer passed through.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_cpu_idle_exit as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_cpu_idle_exit; tracepoint: __tracepoint_android_vh_cpu_idle_exit;
            raw: ($state: $crate::ffi::c_int, $dev: *mut $crate::bindings::cpuidle_device);
            safe: ($state: $crate::ffi::c_int, $dev: *mut $crate::bindings::cpuidle_device);
            valid: true;
            convert: ($state, $dev); body: $body
        }
    };
}

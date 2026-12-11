// SPDX-License-Identifier: GPL-2.0

//! Audited preemption and IRQ toggle hooks (kernel/trace/trace_preemptirq.c), for r73.
//!
//! These run in the most constrained context the kernel has: inside every `preempt_disable()`
//! and `local_irq_disable()` (and their enable halves) of the CPU, never in NMI context (each call
//! site tests `in_nmi()`), and only with `CONFIG_TRACE_PREEMPT_TOGGLE` or `CONFIG_TRACE_IRQFLAGS`
//! (gki_defconfig sets neither). The arguments are the two caller addresses, copied by value. A
//! body may only read the clock and update this CPU's own data with plain stores or atomics. It
//! must not sleep, allocate, print, take any lock (a spinlock disables preemption and enters the
//! hook again), enable or disable preemption or IRQs, raise a softirq, wake a task, or call
//! anything that can be traced, since every such call recurses into these hooks.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_preempt {
    // r73 kernel/trace/trace_preemptirq.c:132, in trace_preempt_off(), from
    // preempt_latency_start() after the preemption count was raised: preemption is off.
    (android_rvh_preempt_disable, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ip:ident, $parent_ip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: scalar arguments only.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_preempt_disable as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_preempt_disable; tracepoint: __tracepoint_android_rvh_preempt_disable;
            raw: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            safe: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            valid: true;
            convert: ($ip, $parent_ip); body: $body
        }
    };
    // r73 trace_preemptirq.c:123, in trace_preempt_on(), from preempt_latency_stop() before
    // the preemption count drops: preemption is still off.
    (android_rvh_preempt_enable, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ip:ident, $parent_ip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: scalar arguments only.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_preempt_enable as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_preempt_enable; tracepoint: __tracepoint_android_rvh_preempt_enable;
            raw: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            safe: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            valid: true;
            convert: ($ip, $parent_ip); body: $body
        }
    };
    // r73 trace_preemptirq.c:90 (trace_hardirqs_off_finish(), entry code) and :108
    // (trace_hardirqs_off()), after IRQs were disabled, once per IRQs-off section of this CPU.
    (android_rvh_irqs_disable, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ip:ident, $parent_ip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: scalar arguments only.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_irqs_disable as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_irqs_disable; tracepoint: __tracepoint_android_rvh_irqs_disable;
            raw: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            safe: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            valid: true;
            convert: ($ip, $parent_ip); body: $body
        }
    };
    // r73 trace_preemptirq.c:49 (trace_hardirqs_on_prepare(), entry code) and :64
    // (trace_hardirqs_on()), before IRQs are enabled again: IRQs are still off.
    (android_rvh_irqs_enable, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ip:ident, $parent_ip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: scalar arguments only.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_irqs_enable as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_irqs_enable; tracepoint: __tracepoint_android_rvh_irqs_enable;
            raw: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            safe: ($ip: $crate::ffi::c_ulong, $parent_ip: $crate::ffi::c_ulong);
            valid: true;
            convert: ($ip, $parent_ip); body: $body
        }
    };
}

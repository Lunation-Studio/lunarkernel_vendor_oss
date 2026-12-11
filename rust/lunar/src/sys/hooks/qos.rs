// SPDX-License-Identifier: GPL-2.0

//! Audited frequency QoS hooks (kernel/power/qos.c), for r73.
//!
//! The caller of each `freq_qos_*_request()` function owns the request for the call, and the
//! constraints of a request outlive it. lunar has no view of either object, so both stay raw.
//! The probes run with preemption off: do not sleep or call back into frequency QoS.

use crate::cpufreq::Limit;

// `enum freq_qos_req_type` values, include/linux/pm_qos.h:81-82 on r73 and r75. A hook entry
// checks them against bindgen where it expands.
const MIN: u32 = 1;
const MAX: u32 = 2;

crate::__lunar_hook_enum! {
    unsafe;
    /// `enum freq_qos_req_type` (an `unsigned int`) at the probe boundary, which kCFI names.
    #[doc(hidden)]
    pub struct FreqQosType: u32, c_name: "freq_qos_req_type", encoding: "17freq_qos_req_type";
}

impl FreqQosType {
    /// The bound, or `None` for a value that is not a request type.
    #[doc(hidden)]
    #[inline]
    pub fn limit(self) -> Option<Limit> {
        match self.0 {
            MIN => Some(Limit::Minimum),
            MAX => Some(Limit::Maximum),
            _ => None,
        }
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_qos {
    // r73 kernel/power/qos.c:560, at the end of freq_qos_add_request(), after the request was
    // linked (or, when ret < 0, reset at qos.c:556-557). kind is the caller's type argument,
    // `None` when it is not FREQ_QOS_MIN or FREQ_QOS_MAX; value and ret are scalars.
    (android_vh_freq_qos_add_request, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $qos:ident, $req:ident, $kind:ident, $value:ident, $ret:ident $(,)?), $body:tt) => {
        const _: () = {
            assert!($crate::bindings::freq_qos_req_type_FREQ_QOS_MIN as u32 == 1);
            assert!($crate::bindings::freq_qos_req_type_FREQ_QOS_MAX as u32 == 2);
            assert!(::core::mem::size_of::<$crate::bindings::freq_qos_req_type>() == 4);
        };
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: pointers passed through, scalars copied.
            unsafe; @implementation [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_freq_qos_add_request as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_freq_qos_add_request; tracepoint: __tracepoint_android_vh_freq_qos_add_request;
            raw: ($qos: *mut $crate::bindings::freq_constraints, $req: *mut $crate::bindings::freq_qos_request,
                  $kind: $crate::hooks::FreqQosType, $value: $crate::ffi::c_int, $ret: $crate::ffi::c_int);
            prototype: (*mut $crate::bindings::freq_constraints, *mut $crate::bindings::freq_qos_request,
                        $crate::bindings::freq_qos_req_type, $crate::ffi::c_int, $crate::ffi::c_int);
            safe: ($qos: *mut $crate::bindings::freq_constraints, $req: *mut $crate::bindings::freq_qos_request,
                   $kind: Option<$crate::cpufreq::Limit>, $value: $crate::ffi::c_int, $ret: $crate::ffi::c_int);
            valid: true;
            convert: ($qos, $req, $kind.limit(), $value, $ret); body: $body
        }
    };
    // r73 qos.c:585, in freq_qos_update_request(), for an active request, before C compares
    // and applies the new value.
    (android_vh_freq_qos_update_request, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $req:ident, $value:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a pointer passed through, a scalar copied.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_freq_qos_update_request as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_freq_qos_update_request; tracepoint: __tracepoint_android_vh_freq_qos_update_request;
            raw: ($req: *mut $crate::bindings::freq_qos_request, $value: $crate::ffi::c_int);
            safe: ($req: *mut $crate::bindings::freq_qos_request, $value: $crate::ffi::c_int);
            valid: true;
            convert: ($req, $value); body: $body
        }
    };
    // r73 qos.c:614, in freq_qos_remove_request(), for an active request, before C unlinks it.
    (android_vh_freq_qos_remove_request, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $req:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a pointer passed through.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_freq_qos_remove_request as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_freq_qos_remove_request; tracepoint: __tracepoint_android_vh_freq_qos_remove_request;
            raw: ($req: *mut $crate::bindings::freq_qos_request);
            safe: ($req: *mut $crate::bindings::freq_qos_request);
            valid: true;
            convert: ($req); body: $body
        }
    };
}

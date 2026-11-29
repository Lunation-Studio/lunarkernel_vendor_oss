// SPDX-License-Identifier: GPL-2.0

//! Audited vmscan hook table. All entries support r73, r75 and r66.

/// Dispatches vmscan table entries to native Rust probes.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_vmscan {
    // r73 mm/vmscan.c:2593,2873; r75:2719,2923; r66:2709,2913.
    // Initialized at r73:2578,2872 / r75:2706,2922 before each call.
    // value is a stack-local swappiness, exclusively used by the reclaim caller during the call.
    (android_vh_tune_swappiness, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $value:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_tune_swappiness as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_tune_swappiness; tracepoint: __tracepoint_android_vh_tune_swappiness;
            raw: ($value: *mut $crate::ffi::c_int);
            safe: ($value: &mut $crate::ffi::c_int);
            valid: !$value.is_null();
            convert: (&mut *$value); body: $body
        }
    };
    // r73 mm/shrinker.c:624,626; r75/r66:626,628. bypass is initialized false
    // in the caller's exclusive stack-local bool.
    // memcg may be NULL; otherwise shrink_slab's reclaim caller retains its css reference
    // (shrink_node_memcgs / shrink_slab_memcg), allowing to_owned before returning. RCU alone
    // is never used to justify css_get. Scalars are copied; all borrows end at callback return.
    (android_vh_shrink_slab_bypass, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $gfp:ident, $nid:ident, $memcg:ident, $priority:ident, $bypass:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal android_vh_shrink_slab_bypass as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_shrink_slab_bypass; tracepoint: __tracepoint_android_vh_shrink_slab_bypass;
            raw: ($gfp: $crate::bindings::gfp_t, $nid: $crate::ffi::c_int, $memcg: *mut $crate::bindings::mem_cgroup, $priority: $crate::ffi::c_int, $bypass: *mut bool);
            safe: ($gfp: $crate::bindings::gfp_t, $nid: $crate::ffi::c_int, $memcg: Option<&$crate::cgroup::MemCgroup>, $priority: $crate::ffi::c_int, $bypass: &mut bool);
            valid: !$bypass.is_null();
            convert: ($gfp, $nid, if $memcg.is_null() { None } else { Some($crate::cgroup::MemCgroup::from_raw($memcg)) }, $priority, &mut *$bypass); body: $body
        }
    };
}

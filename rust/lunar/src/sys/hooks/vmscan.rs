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
    (android_vh_tune_swappiness, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $value:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe;
            [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_tune_swappiness as $id;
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
    // r73 mm/vmscan.c:2668; r75:2773, at get_scan_count()'s out label. scan_balance is that
    // function's stack local, set on every path before the label (r73:2572, r75:2701).
    // ScanBalance never writes SCAN_FRACT over another value: the fractions it needs are
    // computed only on the way to SCAN_FRACT and are uninitialized otherwise.
    (android_vh_tune_scan_type, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $scan:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; @implementation [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_tune_scan_type as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_tune_scan_type; tracepoint: __tracepoint_android_vh_tune_scan_type;
            raw: ($scan: *mut $crate::mm::ScanBalance); prototype: (*mut $crate::bindings::scan_balance);
            safe: ($scan: &mut $crate::mm::ScanBalance);
            valid: !$scan.is_null();
            convert: ($crate::mm::ScanBalance::from_raw($scan)); body: $body
        }
    };
    // r73 mm/vmscan.c:6235; r75:6300, the first statement of shrink_node(). The node is
    // online; target_mem_cgroup is NULL for global reclaim, otherwise the reclaim caller holds
    // a reference on it for the whole reclaim.
    (android_vh_shrink_node, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $pgdat:ident, $memcg:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_shrink_node as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_shrink_node; tracepoint: __tracepoint_android_vh_shrink_node;
            raw: ($pgdat: *mut $crate::bindings::pglist_data, $memcg: *mut $crate::bindings::mem_cgroup);
            safe: ($pgdat: &$crate::mm::PgData, $memcg: Option<&$crate::cgroup::MemCgroup>);
            valid: !$pgdat.is_null();
            convert: ($crate::mm::PgData::from_raw($pgdat), if $memcg.is_null() { None } else { Some($crate::cgroup::MemCgroup::from_raw($memcg)) }); body: $body
        }
    };
    // r73 mm/vmscan.c:6171; r75:6236, in shrink_node_memcgs()'s loop. memcg comes from
    // mem_cgroup_iter(), which holds a reference on it until the next step; it is NULL when
    // the memory controller is disabled. skip is a stack local reset to false for every memcg.
    (android_vh_shrink_node_memcgs, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $memcg:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_shrink_node_memcgs as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_shrink_node_memcgs; tracepoint: __tracepoint_android_vh_shrink_node_memcgs;
            raw: ($memcg: *mut $crate::bindings::mem_cgroup, $skip: *mut bool);
            safe: ($memcg: Option<&$crate::cgroup::MemCgroup>, $skip: &mut bool);
            valid: !$skip.is_null();
            convert: (if $memcg.is_null() { None } else { Some($crate::cgroup::MemCgroup::from_raw($memcg)) }, &mut *$skip); body: $body
        }
    };
    // r73 mm/vmscan.c:5139; r75:5186, in shrink_many() (MGLRU, controller enabled). memcg is
    // non-NULL and held by the mem_cgroup_tryget() just before, inside rcu_read_lock().
    // bypass is declared once per call (r73:5108, r75:5155) and not reset between memcgs, so
    // it may come in true from the previous memcg (the mm/mglru_memcg_bypass patch resets it,
    // a stock tree does not): write it on every call.
    (android_vh_should_memcg_bypass, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $memcg:ident, $priority:ident, $bypass:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: this audited entry establishes the C argument and registration contract.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_should_memcg_bypass as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_should_memcg_bypass; tracepoint: __tracepoint_android_vh_should_memcg_bypass;
            raw: ($memcg: *mut $crate::bindings::mem_cgroup, $priority: $crate::ffi::c_int, $bypass: *mut bool);
            safe: ($memcg: &$crate::cgroup::MemCgroup, $priority: $crate::ffi::c_int, $bypass: &mut bool);
            valid: !$memcg.is_null() && !$bypass.is_null();
            convert: ($crate::cgroup::MemCgroup::from_raw($memcg), $priority, &mut *$bypass); body: $body
        }
    };
}

// SPDX-License-Identifier: GPL-2.0

//! Audited cgroup hooks. The adapters expose only the subsystem id and the taskset cursor.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_cgroup {
    // r66 kernel/cgroup/cgroup.c:2760, r73 :2679: cgroup_migrate_execute() runs under
    // cgroup_mutex with the threadgroups locked, after the migration commit and right before
    // ss->attach(); tset->ssid names ss, so the cursor yields this subsystem's css.
    (android_vh_cgroup_attach, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $ss:ident, $tset:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the migration locks keep the subsystem, taskset, tasks and css live for
            // the call; only the taskset cursor is written, as by C's own iteration.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_cgroup_attach as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_cgroup_attach; tracepoint: __tracepoint_android_vh_cgroup_attach;
            raw: ($ss: *mut $crate::bindings::cgroup_subsys, $tset: *mut $crate::bindings::cgroup_taskset);
            safe: ($ss: &$crate::cgroup::Subsys, $tset: &$crate::cgroup::Taskset);
            valid: !$ss.is_null() && !$tset.is_null();
            convert: ($crate::cgroup::Subsys::from_raw($ss), $crate::cgroup::Taskset::from_raw($tset));
            body: $body
        }
    };
}

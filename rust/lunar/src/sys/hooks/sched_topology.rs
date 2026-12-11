// SPDX-License-Identifier: GPL-2.0

//! Audited topology, capacity and CPU placement hooks (kernel/sched/topology.c,
//! drivers/base/arch_topology.c and the placement checks of kernel/sched/core.c), for r73.
//!
//! Stack outputs that C initializes before the call are `&mut`. A CPU number that C uses as an
//! index without checking is a `cpu::Slot`, which only takes a possible CPU.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_sched_topology {
    // r73 kernel/sched/topology.c:228, in sched_is_eas_possible(), called from the
    // energy_aware sysctl handler (topology.c:306, process context, no lock) and from
    // build_perf_domains() (topology.c:445), from partition_sched_domains_locked()
    // (topology.c:2784, sched_domains_mutex asserted at topology.c:2707, CPU hotplug lock
    // held). eas_check is the caller's stack local, false at topology.c:226. The call is not
    // atomic, but a body must not take sched_domains_mutex or the hotplug lock (for example by
    // rebuilding the domains), which deadlocks on the second path.
    (android_rvh_build_perf_domains, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $eas_check:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: an exclusive, initialized stack output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_build_perf_domains as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_build_perf_domains; tracepoint: __tracepoint_android_rvh_build_perf_domains;
            raw: ($eas_check: *mut bool);
            safe: ($eas_check: &mut bool);
            valid: !$eas_check.is_null();
            convert: (&mut *$eas_check); body: $body
        }
    };
    // r73 drivers/base/arch_topology.c:219, in topology_update_hw_pressure(), after it stored
    // cpu's new hw_pressure. The function is exported (arch_topology.c:222); the r73 caller is
    // qcom-cpufreq-hw.c:353 (a work item), and modules may call it from contexts r73 does not
    // show. Do not sleep.
    (android_rvh_update_thermal_stats, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a scalar argument only.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_update_thermal_stats as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_update_thermal_stats; tracepoint: __tracepoint_android_rvh_update_thermal_stats;
            raw: ($cpu: $crate::ffi::c_int);
            safe: ($cpu: $crate::ffi::c_int);
            valid: true;
            convert: ($cpu); body: $body
        }
    };
    // r73 arch_topology.c:291, in update_topology_flags_workfn() (a work item), after
    // rebuild_sched_domains() returned. The C argument is always NULL, so the body gets `()`.
    // The probe runs with preemption off: do not sleep.
    (android_vh_update_topology_flags_workfn, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $unused:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the pointer argument is not used.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* android_vh_update_topology_flags_workfn as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_update_topology_flags_workfn; tracepoint: __tracepoint_android_vh_update_topology_flags_workfn;
            raw: (_unused: *mut $crate::ffi::c_void);
            safe: ($unused: ());
            valid: true;
            convert: (()); body: $body
        }
    };
    // r73 kernel/sched/core.c:1243, in get_nohz_timer_target(), whose only r73 caller is
    // get_target_base() (time/hrtimer.c:237), from switch_hrtimer_base() (hrtimer.c:1281) with
    // the hrtimer base's raw spinlock held and IRQs off. cpu is the caller's stack local, this
    // CPU at core.c:1238, and done is false at core.c:1241. With done set, C indexes the
    // per-CPU hrtimer bases with cpu unchecked. Do not sleep, take a runqueue lock or start
    // an hrtimer.
    (android_rvh_get_nohz_timer_target, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident, $done:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: distinct, initialized stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_get_nohz_timer_target as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_get_nohz_timer_target; tracepoint: __tracepoint_android_rvh_get_nohz_timer_target;
            raw: ($cpu: *mut $crate::ffi::c_int, $done: *mut bool);
            safe: ($cpu: &mut $crate::cpu::Slot, $done: &mut bool);
            valid: !$cpu.is_null() && !$done.is_null();
            convert: ($crate::cpu::Slot::from_mut(&mut *$cpu), &mut *$done); body: $body
        }
    };
    // r73 core.c:2596, in is_cpu_allowed(), after C checked that cpu is in the task's mask.
    // Its callers hold the task's runqueue lock or pi_lock, with IRQs off, which keeps the
    // task: __migrate_task() (core.c:2698, runqueue locked), __set_cpus_allowed_ptr_locked()
    // (core.c:3319, task_rq_lock()), select_fallback_rq() (core.c:3712 and :3720, whose
    // callers hold one of the two), select_task_rq() (core.c:3792, pi_lock asserted at
    // core.c:3773) and the core-scheduling steal (core.c:7007, both runqueues locked).
    // allowed is the caller's stack local, true at core.c:2585. Do not sleep or take a
    // runqueue lock.
    (android_rvh_is_cpu_allowed, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $cpu:ident, $allowed:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the caller's lock keeps the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_is_cpu_allowed as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_is_cpu_allowed; tracepoint: __tracepoint_android_rvh_is_cpu_allowed;
            raw: ($task: *mut $crate::bindings::task_struct, $cpu: $crate::ffi::c_int, $allowed: *mut bool);
            safe: ($task: &$crate::task::Task, $cpu: $crate::ffi::c_int, $allowed: &mut bool);
            valid: !$task.is_null() && !$allowed.is_null();
            convert: ($crate::task::Task::from_raw($task), $cpu, &mut *$allowed); body: $body
        }
    };
    // r73 core.c:3306, in __set_cpus_allowed_ptr_locked(), called after task_rq_lock()
    // (core.c:3346 and :3391): the task's pi_lock and runqueue lock are held, IRQs off.
    // valid_mask is cpu_active_mask or cpu_online_mask (core.c:3249, :3267), global masks;
    // new_mask is the caller's affinity_context mask, unchanged during the call. dest_cpu is
    // the caller's stack local, set at core.c:3305; C rejects a value >= nr_cpu_ids
    // (core.c:3307). Do not sleep or take a runqueue lock.
    (android_rvh_set_cpus_allowed_by_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $valid_mask:ident, $new_mask:ident, $task:ident, $dest_cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: live masks, the locks keep the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_set_cpus_allowed_by_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_set_cpus_allowed_by_task; tracepoint: __tracepoint_android_rvh_set_cpus_allowed_by_task;
            raw: ($valid_mask: *const $crate::bindings::cpumask, $new_mask: *const $crate::bindings::cpumask,
                  $task: *mut $crate::bindings::task_struct, $dest_cpu: *mut $crate::ffi::c_uint);
            safe: ($valid_mask: &$crate::cpumask::Cpumask, $new_mask: &$crate::cpumask::Cpumask,
                   $task: &$crate::task::Task, $dest_cpu: &mut $crate::ffi::c_uint);
            valid: !$valid_mask.is_null() && !$new_mask.is_null() && !$task.is_null() && !$dest_cpu.is_null();
            convert: (
                $crate::cpumask::Cpumask::as_ref($valid_mask),
                $crate::cpumask::Cpumask::as_ref($new_mask),
                $crate::task::Task::from_raw($task),
                &mut *$dest_cpu
            ); body: $body
        }
    };
}

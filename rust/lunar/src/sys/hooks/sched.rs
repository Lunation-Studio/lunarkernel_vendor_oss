// SPDX-License-Identifier: GPL-2.0
//! Audited scheduler hooks. Callers retain input objects and own the exclusive stack outputs.
//! Raw pointers preserve the C ABI without exposing any unguarded field access.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_sched {
    (android_rvh_try_to_wake_up_success, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $p:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the scheduler retains input objects and exclusive initialized bool outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_try_to_wake_up_success as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_try_to_wake_up_success; tracepoint: __tracepoint_android_rvh_try_to_wake_up_success;
            raw: ($p: *mut $crate::bindings::task_struct); safe: ($p: *mut $crate::bindings::task_struct);
            valid: !$p.is_null(); convert: ($p); body: $body
        }
    };
    (android_rvh_cpufreq_transition, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $p:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the scheduler retains input objects and exclusive initialized bool outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_cpufreq_transition as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_cpufreq_transition; tracepoint: __tracepoint_android_rvh_cpufreq_transition;
            raw: ($p: *mut $crate::bindings::cpufreq_policy); safe: ($p: *mut $crate::bindings::cpufreq_policy);
            valid: !$p.is_null(); convert: ($p); body: $body
        }
    };
    (android_rvh_cpuset_fork, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $p:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the scheduler retains input objects and exclusive initialized bool outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_cpuset_fork as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_cpuset_fork; tracepoint: __tracepoint_android_rvh_cpuset_fork;
            raw: ($p: *mut $crate::bindings::task_struct, $skip: *mut bool); safe: ($p: *mut $crate::bindings::task_struct, $skip: &mut bool);
            valid: !$p.is_null() && !$skip.is_null(); convert: ($p, &mut *$skip); body: $body
        }
    };
    (android_vh_sched_setaffinity_early, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $p:ident, $mask:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the scheduler retains input objects and exclusive initialized bool outputs.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_sched_setaffinity_early as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_sched_setaffinity_early; tracepoint: __tracepoint_android_vh_sched_setaffinity_early;
            raw: ($p: *mut $crate::bindings::task_struct, $mask: *const $crate::bindings::cpumask, $skip: *mut bool); safe: ($p: *mut $crate::bindings::task_struct, $mask: *const $crate::bindings::cpumask, $skip: &mut bool);
            valid: !$p.is_null() && !$skip.is_null(); convert: ($p, $mask, &mut *$skip); body: $body
        }
    };
    (android_rvh_set_cpus_allowed_ptr, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $p:ident, $ctx:ident, $skip:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the scheduler retains input objects and exclusive initialized bool outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_set_cpus_allowed_ptr as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_set_cpus_allowed_ptr; tracepoint: __tracepoint_android_rvh_set_cpus_allowed_ptr;
            raw: ($p: *mut $crate::bindings::task_struct, $ctx: *mut $crate::bindings::affinity_context, $skip: *mut bool); safe: ($p: *mut $crate::bindings::task_struct, $ctx: *mut $crate::bindings::affinity_context, $skip: &mut bool);
            valid: !$p.is_null() && !$skip.is_null(); convert: ($p, $ctx, &mut *$skip); body: $body
        }
    };
    // r73 kernel/sched/core.c:4751,4756,4758; r75:4752,4757,4759.
    // flags is an initialized by-value parameter, then ORed with WF_TTWU; exclusive stack storage.
    // The wakeup caller retains task for the invocation.
    (android_rvh_try_to_wake_up_begin, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $state:ident, $flags:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_try_to_wake_up_begin as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_try_to_wake_up_begin; tracepoint: __tracepoint_android_rvh_try_to_wake_up_begin;
            raw: ($task: *mut $crate::bindings::task_struct, $state: u32, $flags: *mut i32);
            safe: ($task: &$crate::task::Task, $state: u32, $flags: &mut i32);
            valid: !$task.is_null() && !$flags.is_null();
            convert: (&*$task.cast::<$crate::task::Task>(), $state, &mut *$flags); body: $body
        }
    };
    // r73 kernel/sched/core.c:5371; r75:5380: caller owns the newly forked task, unpublished: copy_process()'s
    // error path frees it whatever its usage count (r73 kernel/fork.c:2724), so the view offers no reference.
    (android_rvh_finish_prio_fork, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above retains objects, locks and exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_finish_prio_fork as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_finish_prio_fork; tracepoint: __tracepoint_android_rvh_finish_prio_fork;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Unpublished);
            valid: !$task.is_null();
            convert: ($crate::task::Unpublished::from_raw($task)); body: $body
        }
    };
    // r66 arch/arm64/kernel/process.c:786, r73 :654: __switch_to() runs with IRQs off under the
    // runqueue lock; both tasks stay live for the switch. Only shared task access is exposed.
    (android_vh_is_fpsimd_save, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $prev:ident, $next:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps both tasks live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_is_fpsimd_save as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_is_fpsimd_save; tracepoint: __tracepoint_android_vh_is_fpsimd_save;
            raw: ($prev: *mut $crate::bindings::task_struct, $next: *mut $crate::bindings::task_struct);
            safe: ($prev: &$crate::task::Task, $next: &$crate::task::Task);
            valid: !$prev.is_null() && !$next.is_null();
            convert: ($crate::task::Task::from_raw($prev), $crate::task::Task::from_raw($next)); body: $body
        }
    };
    // The sched_switch trace event, a plain tracepoint: r73 include/trace/events/sched.h:222
    // (bool preempt, struct task_struct *prev, struct task_struct *next, unsigned int
    // prev_state). r73 kernel/sched/core.c:7873 calls it from __schedule() with IRQs off
    // (:7739) and the runqueue's raw spinlock held (:7759), before context_switch(): both
    // tasks stay live for the call. Only non-sleeping, IRQ-safe work that takes no rq lock;
    // only shared task access is exposed.
    (sched_switch, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $preempt:ident, $prev:ident, $next:ident, $state:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps both tasks live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal sched_switch as $id;
            data: $data: $data_ty;
            iterator: __traceiter_sched_switch; tracepoint: __tracepoint_sched_switch;
            raw: ($preempt: bool, $prev: *mut $crate::bindings::task_struct, $next: *mut $crate::bindings::task_struct, $state: $crate::ffi::c_uint);
            safe: ($preempt: bool, $prev: &$crate::task::Task, $next: &$crate::task::Task, $state: u32);
            valid: !$prev.is_null() && !$next.is_null();
            convert: ($preempt, $crate::task::Task::from_raw($prev), $crate::task::Task::from_raw($next), $state); body: $body
        }
    };
    // r66 kernel/sched/core.c:5321, r73 :5311: sched_fork() is called by copy_process(), which
    // owns the new task, unpublished: copy_process()'s error path frees it whatever its usage
    // count (r73 kernel/fork.c:2724), so the view offers no reference.
    (android_rvh_sched_fork, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the new task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_fork as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_fork; tracepoint: __tracepoint_android_rvh_sched_fork;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Unpublished);
            valid: !$task.is_null();
            convert: ($crate::task::Unpublished::from_raw($task)); body: $body
        }
    };
}

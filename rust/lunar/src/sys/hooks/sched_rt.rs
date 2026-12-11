// SPDX-License-Identifier: GPL-2.0

//! Audited real-time class hooks (kernel/sched/rt.c), for r73.
//!
//! Stack outputs that C initializes before the call are `&mut`. A CPU number that C uses as an
//! index without checking is a `cpu::Slot`, which only takes a possible CPU.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_sched_rt {
    // r73 kernel/sched/rt.c:1935, in find_lowest_rq(), called from select_task_rq_rt()
    // (rt.c:1669, under the waking task's pi_lock and the RCU read lock at rt.c:1621),
    // find_lock_lowest_rq() (rt.c:2123) and the equal-priority push check (rt.c:2209), both
    // with the task's runqueue locked. IRQs are off in all three, which keeps sched_ctx and,
    // when not NULL (rt.c:1914 tests it), exec_ctx. mask is this CPU's local_cpu_mask
    // (rt.c:1905), scratch that only find_lowest_rq() uses, with IRQs off: exclusive for the
    // call, filled by cpupri_find() when ret is nonzero, and read by C afterwards. lowest_cpu
    // is the caller's stack local, -1 at rt.c:1907; C returns a value >= 0 as the CPU.
    // Do not sleep, wake a task or take a runqueue lock: waking a realtime task re-enters
    // find_lowest_rq() on this CPU (rt.c:1669) and rewrites mask.
    (android_rvh_find_lowest_rq, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $sched_ctx:ident, $exec_ctx:ident, $mask:ident, $ret:ident, $lowest_cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: tasks kept, exclusive mask and output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_find_lowest_rq as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_find_lowest_rq; tracepoint: __tracepoint_android_rvh_find_lowest_rq;
            raw: ($sched_ctx: *mut $crate::bindings::task_struct, $exec_ctx: *mut $crate::bindings::task_struct,
                  $mask: *mut $crate::bindings::cpumask, $ret: $crate::ffi::c_int, $lowest_cpu: *mut $crate::ffi::c_int);
            safe: ($sched_ctx: &$crate::task::Task, $exec_ctx: Option<&$crate::task::Task>,
                   $mask: &mut $crate::cpumask::Cpumask, $ret: $crate::ffi::c_int, $lowest_cpu: &mut $crate::cpu::Slot);
            valid: !$sched_ctx.is_null() && !$mask.is_null() && !$lowest_cpu.is_null();
            convert: (
                $crate::task::Task::from_raw($sched_ctx),
                if $exec_ctx.is_null() { None } else { Some($crate::task::Task::from_raw($exec_ctx)) },
                $crate::cpumask::Cpumask::as_mut_ref($mask),
                $ret,
                $crate::cpu::Slot::from_mut(&mut *$lowest_cpu)
            ); body: $body
        }
    };
    // r73 rt.c:2358, in rto_next_cpu(), called from tell_cpu_to_push() (rt.c:2414, under
    // rd->rto_lock taken at rt.c:2405, from pull_rt_task() rt.c:2489 with this runqueue
    // locked) and rto_push_irq_work_func() (rt.c:2451, hard IRQ, rto_lock taken at rt.c:2448).
    // IRQs are off. The mask is rd->rto_mask, which rt_set_overload() changes with atomic bit
    // operations without rto_lock, so it is shared; the root domain stays allocated through
    // the runqueue lock (tell_cpu_to_push()) or the sched_get_rd() reference of the queued
    // irq_work (rt.c:2422). cpu is the caller's stack local, set at rt.c:2355; C checks it
    // against nr_cpu_ids (rt.c:2362). Do not sleep or take a runqueue lock.
    (android_rvh_rto_next_cpu, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rto_cpu:ident, $mask:ident, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a live shared mask, an exclusive output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_rto_next_cpu as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_rto_next_cpu; tracepoint: __tracepoint_android_rvh_rto_next_cpu;
            raw: ($rto_cpu: $crate::ffi::c_int, $mask: *mut $crate::bindings::cpumask, $cpu: *mut $crate::ffi::c_int);
            safe: ($rto_cpu: $crate::ffi::c_int, $mask: &$crate::cpumask::Cpumask, $cpu: &mut $crate::ffi::c_int);
            valid: !$mask.is_null() && !$cpu.is_null();
            convert: ($rto_cpu, $crate::cpumask::Cpumask::as_ref($mask), &mut *$cpu); body: $body
        }
    };
    // r73 rt.c:1610, in select_task_rq_rt(), rt_sched_class.select_task_rq, called from
    // select_task_rq() (core.c:3776, p->pi_lock asserted at core.c:3773) and sched_exec()
    // (core.c:6146, under p->pi_lock at core.c:6145). IRQs are off; pi_lock keeps the task.
    // No runqueue lock is held. new_cpu is the caller's stack local, -1 at rt.c:1606; C uses a
    // value >= 0 as the CPU (sched_exec() indexes cpu_active() with it, core.c:6150).
    // Do not sleep or take a runqueue lock.
    (android_rvh_select_task_rq_rt, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $prev_cpu:ident, $sd_flag:ident, $wake_flags:ident, $new_cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: pi_lock keeps the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_select_task_rq_rt as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_select_task_rq_rt; tracepoint: __tracepoint_android_rvh_select_task_rq_rt;
            raw: ($task: *mut $crate::bindings::task_struct, $prev_cpu: $crate::ffi::c_int, $sd_flag: $crate::ffi::c_int,
                  $wake_flags: $crate::ffi::c_int, $new_cpu: *mut $crate::ffi::c_int);
            safe: ($task: &$crate::task::Task, $prev_cpu: $crate::ffi::c_int, $sd_flag: $crate::ffi::c_int,
                   $wake_flags: $crate::ffi::c_int, $new_cpu: &mut $crate::cpu::Slot);
            valid: !$task.is_null() && !$new_cpu.is_null();
            convert: ($crate::task::Task::from_raw($task), $prev_cpu, $sd_flag, $wake_flags, $crate::cpu::Slot::from_mut(&mut *$new_cpu)); body: $body
        }
    };
}

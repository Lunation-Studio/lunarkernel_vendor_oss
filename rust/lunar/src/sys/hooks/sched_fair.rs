// SPDX-License-Identifier: GPL-2.0

//! Audited CFS and load-balance hooks (kernel/sched/fair.c), for r73.
//!
//! A runqueue argument is `&RqLocked` only where every r73 caller holds that runqueue's lock
//! (gki_defconfig has no `CONFIG_SCHED_CORE`, so that is `rq->__lock`); otherwise it is `&Rq`.
//! Stack outputs that C initializes before the call are `&mut`. A CPU number that C uses as an
//! index without checking is a `cpu::Slot`, and the capacity that C divides by a
//! `cpu::CapacitySlot`. Pointers to
//! objects that lunar has no view of, and outputs whose valid values no Rust type expresses,
//! stay raw: a body passes them to C in a feature's `ffi/` code.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_sched_fair {
    // r73 kernel/sched/fair.c:10343, in update_cpu_capacity(), reached through
    // update_group_capacity() from load balancing (fair.c:11384, under the RCU read lock of
    // sched_balance_domains() fair.c:12535 or sched_balance_newidle() fair.c:13204) and from
    // domain building (topology.c:1346, under sched_domains_mutex). No runqueue lock is held.
    // capacity is the caller's stack local, initialized at fair.c:10337 to at most the CPU's
    // capacity (scale_rt_capacity(), at most SCHED_CAPACITY_SCALE) and clamped to at least 1 at
    // fair.c:10341. C divides by it and by group sums of it later (fair.c:10763), so the body
    // gets a CapacitySlot, which keeps it in that range.
    (android_rvh_update_cpu_capacity, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident, $capacity:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: an exclusive, initialized stack output, which
            // the slot keeps from 1 to SCHED_CAPACITY_SCALE.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_update_cpu_capacity as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_update_cpu_capacity; tracepoint: __tracepoint_android_rvh_update_cpu_capacity;
            raw: ($cpu: $crate::ffi::c_int, $capacity: *mut $crate::ffi::c_ulong);
            safe: ($cpu: $crate::ffi::c_int, $capacity: &mut $crate::cpu::CapacitySlot);
            valid: !$capacity.is_null();
            convert: ($cpu, $crate::cpu::CapacitySlot::from_mut(&mut *$capacity)); body: $body
        }
    };
    // r73 fair.c:5356, in update_misfit_status(). Its three r73 callers hold rq's lock:
    // sched_balance_newidle() (fair.c:13153, task NULL) and __set_next_task_fair()
    // (fair.c:13651) run inside __schedule() after rq_lock() (core.c:7759), task_tick_fair()
    // (fair.c:13482) inside sched_tick() after rq_lock() (core.c:6295). IRQs are off. task,
    // when not NULL, is rq's current or next task, kept by the lock. need_update is the
    // caller's stack local, initialized true at fair.c:5350. The function is also exported;
    // a module that calls it must hold rq's lock as well, as C requires for the rq fields it
    // writes. Do not sleep or take a runqueue lock.
    (android_rvh_update_misfit_status, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $rq:ident, $need_update:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the lock is held and the task kept by it.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_update_misfit_status as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_update_misfit_status; tracepoint: __tracepoint_android_rvh_update_misfit_status;
            raw: ($task: *mut $crate::bindings::task_struct, $rq: *mut $crate::bindings::rq, $need_update: *mut bool);
            safe: ($task: Option<&$crate::task::Task>, $rq: &$crate::sched::RqLocked, $need_update: &mut bool);
            valid: !$rq.is_null() && !$need_update.is_null();
            convert: (
                if $task.is_null() { None } else { Some($crate::task::Task::from_raw($task)) },
                $crate::sched::RqLocked::from_raw($rq),
                &mut *$need_update
            ); body: $body
        }
    };
    // r73 fair.c:9697, in can_migrate_task(), called from detach_tasks() (fair.c:9846) and
    // detach_one_task() (fair.c:9912) with the source runqueue locked (asserted at fair.c:9693)
    // and IRQs off. task is queued on that runqueue, kept by the lock. can_migrate is the
    // caller's stack local, initialized to 1 at fair.c:9691. Do not sleep or take a runqueue lock.
    (android_rvh_can_migrate_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $dst_cpu:ident, $can_migrate:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the lock keeps the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_can_migrate_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_can_migrate_task; tracepoint: __tracepoint_android_rvh_can_migrate_task;
            raw: ($task: *mut $crate::bindings::task_struct, $dst_cpu: $crate::ffi::c_int, $can_migrate: *mut $crate::ffi::c_int);
            safe: ($task: &$crate::task::Task, $dst_cpu: $crate::ffi::c_int, $can_migrate: &mut $crate::ffi::c_int);
            valid: !$task.is_null() && !$can_migrate.is_null();
            convert: ($crate::task::Task::from_raw($task), $dst_cpu, &mut *$can_migrate); body: $body
        }
    };
    // r73 fair.c:9104, in check_preempt_wakeup_fair(), fair_sched_class.wakeup_preempt
    // (fair.c:13997), which only wakeup_preempt() calls (core.c:2332); that function's
    // callers hold rq's lock (it calls rq_clock_skip_update(), which asserts it, sched.h:1786),
    // and update_curr() just before the hook (fair.c:9103) needs it too. IRQs are off. task is
    // being enqueued on rq, kept by the lock. preempt and nopreempt are distinct stack locals,
    // initialized false at fair.c:9036-9037. se and pse are the sched_entity pointers of the
    // current and the waking hierarchy (pse may be NULL after find_matching_se(), WARNed at
    // fair.c:9075); lunar has no sched_entity view. Do not sleep or take a runqueue lock.
    (android_rvh_check_preempt_wakeup_fair, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $task:ident, $preempt:ident, $nopreempt:ident, $wake_flags:ident, $se:ident, $pse:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the lock is held and keeps the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_check_preempt_wakeup_fair as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_check_preempt_wakeup_fair; tracepoint: __tracepoint_android_rvh_check_preempt_wakeup_fair;
            raw: ($rq: *mut $crate::bindings::rq, $task: *mut $crate::bindings::task_struct, $preempt: *mut bool, $nopreempt: *mut bool,
                  $wake_flags: $crate::ffi::c_int, $se: *mut $crate::bindings::sched_entity, $pse: *mut $crate::bindings::sched_entity);
            safe: ($rq: &$crate::sched::RqLocked, $task: &$crate::task::Task, $preempt: &mut bool, $nopreempt: &mut bool,
                   $wake_flags: $crate::ffi::c_int, $se: *mut $crate::bindings::sched_entity, $pse: *mut $crate::bindings::sched_entity);
            valid: !$rq.is_null() && !$task.is_null() && !$preempt.is_null() && !$nopreempt.is_null();
            convert: (
                $crate::sched::RqLocked::from_raw($rq),
                $crate::task::Task::from_raw($task),
                &mut *$preempt,
                &mut *$nopreempt,
                $wake_flags,
                $se,
                $pse
            ); body: $body
        }
    };
    // r73 fair.c:11783, in sched_balance_find_src_rq(), called from sched_balance_rq()
    // (fair.c:12100) under the RCU read lock of sched_balance_domains() (fair.c:12535) or
    // sched_balance_newidle() (fair.c:13204, after it dropped this runqueue's lock at
    // fair.c:13199). No runqueue lock is held. group belongs to the RCU-protected domain tree
    // (no lunar view). env_cpus is this CPU's load_balance_mask, which C narrows between
    // passes; it is read here. busiest is the caller's stack local, NULL at fair.c:11778:
    // any runqueue is valid for C (it only WARNs if it is the destination, fair.c:12106), and
    // runqueues are static, hence `Option<&'static Rq>`. done is initialized to 0 at fair.c:11781.
    (android_rvh_find_busiest_queue, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $dst_cpu:ident, $group:ident, $env_cpus:ident, $busiest:ident, $done:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: exclusive stack outputs, a live mask.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_find_busiest_queue as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_find_busiest_queue; tracepoint: __tracepoint_android_rvh_find_busiest_queue;
            raw: ($dst_cpu: $crate::ffi::c_int, $group: *mut $crate::bindings::sched_group, $env_cpus: *mut $crate::bindings::cpumask,
                  $busiest: *mut *mut $crate::bindings::rq, $done: *mut $crate::ffi::c_int);
            safe: ($dst_cpu: $crate::ffi::c_int, $group: *mut $crate::bindings::sched_group, $env_cpus: &$crate::cpumask::Cpumask,
                   $busiest: &mut Option<&'static $crate::sched::Rq>, $done: &mut $crate::ffi::c_int);
            valid: !$env_cpus.is_null() && !$busiest.is_null() && !$done.is_null();
            convert: (
                $dst_cpu,
                $group,
                $crate::cpumask::Cpumask::as_ref($env_cpus),
                &mut *$busiest.cast::<Option<&'static $crate::sched::Rq>>(),
                &mut *$done
            ); body: $body
        }
    };
    // r73 fair.c:12626, in find_new_ilb(), called only from kick_ilb() (fair.c:12661), from
    // nohz_balancer_kick() (fair.c:12810) in the tick with IRQs off and no runqueue lock.
    // The mask is nohz.idle_cpus_mask, which other CPUs change with atomic bit operations, so
    // it is shared. new_ilb is the caller's stack local, initialized to nr_cpu_ids at
    // fair.c:12624; C indexes per-CPU data with any other value that is not negative
    // (fair.c:12669), and kicks no CPU for a negative one (fair.c:12662). Do not sleep.
    (android_rvh_find_new_ilb, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $mask:ident, $new_ilb:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a static mask and an exclusive stack output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_find_new_ilb as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_find_new_ilb; tracepoint: __tracepoint_android_rvh_find_new_ilb;
            raw: ($mask: *mut $crate::bindings::cpumask, $new_ilb: *mut $crate::ffi::c_int);
            safe: ($mask: &$crate::cpumask::Cpumask, $new_ilb: &mut $crate::cpu::IlbSlot);
            valid: !$mask.is_null() && !$new_ilb.is_null();
            convert: ($crate::cpumask::Cpumask::as_ref($mask), $crate::cpu::IlbSlot::from_mut(&mut *$new_ilb)); body: $body
        }
    };
    // r73 fair.c:9180, in pick_next_task_fair(), called from __pick_next_task() directly
    // (core.c:6679) and as fair_sched_class.pick_next_task (core.c:6697), inside __schedule()
    // after rq_lock() (core.c:7759): rq is locked and IRQs are off. prev is the task being
    // switched out, kept by the lock. next is the caller's stack local (NULL or the task
    // pick_task_fair() chose); C then sets up whatever task it holds as rq's next CFS task, so
    // it must be a task queued on rq's CFS runqueue. No Rust type proves that, so the slot
    // stays raw. Do not sleep or take a runqueue lock.
    (android_rvh_replace_next_task_fair, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $next:ident, $prev:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the lock is held and keeps prev.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_replace_next_task_fair as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_replace_next_task_fair; tracepoint: __tracepoint_android_rvh_replace_next_task_fair;
            raw: ($rq: *mut $crate::bindings::rq, $next: *mut *mut $crate::bindings::task_struct, $prev: *mut $crate::bindings::task_struct);
            safe: ($rq: &$crate::sched::RqLocked, $next: *mut *mut $crate::bindings::task_struct, $prev: &$crate::task::Task);
            valid: !$rq.is_null() && !$next.is_null() && !$prev.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq), $next, $crate::task::Task::from_raw($prev)); body: $body
        }
    };
    // r73 fair.c:13149, at the start of sched_balance_newidle(), called from balance_fair()
    // (fair.c:9009) and pick_next_task_fair() (fair.c:9238) inside __schedule() after rq_lock()
    // (core.c:7759): rq is locked and IRQs are off. rf is the caller's rq_flags (no lunar view):
    // C code that drops the lock with it must do so in a feature's `ffi/` code, which then must
    // not use the RqLocked borrow after the unlock. pulled_task and done are stack locals,
    // initialized to 0 at fair.c:13146-13147. Do not sleep or take another runqueue lock.
    (android_rvh_sched_newidle_balance, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $rf:ident, $pulled_task:ident, $done:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: the lock is held; exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_newidle_balance as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_newidle_balance; tracepoint: __tracepoint_android_rvh_sched_newidle_balance;
            raw: ($rq: *mut $crate::bindings::rq, $rf: *mut $crate::bindings::rq_flags, $pulled_task: *mut $crate::ffi::c_int, $done: *mut $crate::ffi::c_int);
            safe: ($rq: &$crate::sched::RqLocked, $rf: *mut $crate::bindings::rq_flags, $pulled_task: &mut $crate::ffi::c_int, $done: &mut $crate::ffi::c_int);
            valid: !$rq.is_null() && !$pulled_task.is_null() && !$done.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq), $rf, &mut *$pulled_task, &mut *$done); body: $body
        }
    };
    // r73 fair.c:12724, in nohz_balancer_kick(), called only from sched_balance_trigger()
    // (fair.c:13311), from sched_tick() (core.c:6325) after it released rq's lock
    // (core.c:6312): hard IRQ context, IRQs off, rq unlocked (this CPU's runqueue). flags and
    // done are stack locals, initialized at fair.c:12698-12699 (flags may be NOHZ_STATS_KICK
    // since fair.c:12719). Do not sleep.
    (android_rvh_sched_nohz_balancer_kick, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $flags:ident, $done:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: a static runqueue; exclusive stack outputs.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_nohz_balancer_kick as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_nohz_balancer_kick; tracepoint: __tracepoint_android_rvh_sched_nohz_balancer_kick;
            raw: ($rq: *mut $crate::bindings::rq, $flags: *mut $crate::ffi::c_uint, $done: *mut $crate::ffi::c_int);
            safe: ($rq: &$crate::sched::Rq, $flags: &mut $crate::ffi::c_uint, $done: &mut $crate::ffi::c_int);
            valid: !$rq.is_null() && !$flags.is_null() && !$done.is_null();
            convert: ($crate::sched::Rq::from_raw($rq), &mut *$flags, &mut *$done); body: $body
        }
    };
    // r73 fair.c:8858, in select_task_rq_fair(), fair_sched_class.select_task_rq, called from
    // select_task_rq() (core.c:3776, p->pi_lock asserted at core.c:3773) and sched_exec()
    // (core.c:6146, under p->pi_lock at core.c:6145). IRQs are off; pi_lock keeps the task.
    // No runqueue lock is held. new_cpu is the caller's stack local, -1 at fair.c:8851; C
    // uses a value >= 0 as the CPU (sched_exec() indexes cpu_active() with it, core.c:6150).
    // Do not sleep or take a runqueue lock.
    (android_rvh_select_task_rq_fair, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $prev_cpu:ident, $sd_flag:ident, $wake_flags:ident, $new_cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above: pi_lock keeps the task.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_select_task_rq_fair as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_select_task_rq_fair; tracepoint: __tracepoint_android_rvh_select_task_rq_fair;
            raw: ($task: *mut $crate::bindings::task_struct, $prev_cpu: $crate::ffi::c_int, $sd_flag: $crate::ffi::c_int,
                  $wake_flags: $crate::ffi::c_int, $new_cpu: *mut $crate::ffi::c_int);
            safe: ($task: &$crate::task::Task, $prev_cpu: $crate::ffi::c_int, $sd_flag: $crate::ffi::c_int,
                   $wake_flags: $crate::ffi::c_int, $new_cpu: &mut $crate::cpu::Slot);
            valid: !$task.is_null() && !$new_cpu.is_null();
            convert: ($crate::task::Task::from_raw($task), $prev_cpu, $sd_flag, $wake_flags, $crate::cpu::Slot::from_mut(&mut *$new_cpu)); body: $body
        }
    };
    // The sched_overutilized_tp tracepoint, a bare DECLARE_TRACE: r73
    // include/trace/events/sched.h:1071 (struct root_domain *rd, bool overutilized). r73
    // fair.c:7092, in set_rd_overutilized(), called from check_update_overutilized_status()
    // (fair.c:7103; its callers enqueue_task_fair() fair.c:7286 and task_tick_fair()
    // fair.c:13483 hold the runqueue lock) and from update_sd_lb_stats() (fair.c:11419,
    // fair.c:11421, under the load balancer's RCU read lock). A root domain is freed through
    // call_rcu(), and the probe runs with preemption off (an RCU reader), so rd stays
    // allocated for the call. Do not sleep or take a runqueue lock.
    (sched_overutilized_tp, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident $(@$flag:ident)*;
     ($data:ident : &$data_ty:ty, $rd:ident, $overutilized:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the root domain for the call.
            unsafe; [$($meta),*] $vis struct $name; normal $(@$flag)* sched_overutilized_tp as $id;
            data: $data: $data_ty;
            iterator: __traceiter_sched_overutilized_tp; tracepoint: __tracepoint_sched_overutilized_tp;
            raw: ($rd: *mut $crate::bindings::root_domain, $overutilized: bool);
            safe: ($rd: &$crate::sched::RootDomain, $overutilized: bool);
            valid: !$rd.is_null();
            convert: (&*$rd.cast::<$crate::sched::RootDomain>(), $overutilized); body: $body
        }
    };
}

// SPDX-License-Identifier: GPL-2.0

//! Audited scheduler-core hooks: task placement, enqueue and dequeue, the tick, `__schedule()`,
//! wakeup, fork, exec, CPU hotplug and the cpu cgroup controller. All entries support r73.
//!
//! A runqueue argument is a [`RqLocked`](crate::sched::RqLocked) only where every r73 call site
//! holds that runqueue's lock (`rq->__lock`) for the call; otherwise it is a
//! [`Rq`](crate::sched::Rq). Restricted hooks run without the tracepoint's `preempt_disable()`;
//! the other ones run with preemption disabled (r73 include/linux/tracepoint.h:226).
//!
//! A body that gets a `RqLocked` runs under that runqueue lock: it must not sleep, print with
//! `pr_*!` or wake a task, since printk can wake the console waiter and a wakeup takes runqueue
//! locks.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_sched_core {
    // r73 kernel/sched/sched.h:2274, in __set_task_cpu() when the CPU changes. Its callers hold
    // p->pi_lock or the task's runqueue lock, and so keep p live: set_task_cpu() core.c:3537
    // (either lock, checked at :3514), proxy_set_task_cpu() :3915/:3921 from :3964 (pi_lock,
    // :3938) and :7325 (rq lock, :7296), sched_cgroup_fork() :5412 (pi_lock, :5397),
    // wake_up_new_task() :5475 (pi_lock, :5462), init_idle() :8937 (both, :8907-8908).
    // sched_cgroup_fork() runs from copy_process() (fork.c:2533) before the fork can still fail
    // (fork.c:2535, :2588), and the error path frees the task whatever its count (fork.c:2724),
    // so the task is lent as Unpublished, which cannot take a reference.
    (android_rvh___set_task_cpu, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh___set_task_cpu as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh___set_task_cpu; tracepoint: __tracepoint_android_rvh___set_task_cpu;
            raw: ($task: *mut $crate::bindings::task_struct, $cpu: $crate::ffi::c_uint);
            safe: ($task: &$crate::task::Unpublished, $cpu: u32);
            valid: !$task.is_null();
            convert: ($crate::task::Unpublished::from_raw($task), $cpu); body: $body
        }
    };
    // r73 kernel/sched/core.c:3534, in set_task_cpu() when the CPU changes, before
    // __set_task_cpu(). The caller holds p->pi_lock or the task's runqueue lock (checked at
    // :3514), which keeps p live.
    (android_rvh_set_task_cpu, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_set_task_cpu as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_set_task_cpu; tracepoint: __tracepoint_android_rvh_set_task_cpu;
            raw: ($task: *mut $crate::bindings::task_struct, $cpu: $crate::ffi::c_uint);
            safe: ($task: &$crate::task::Task, $cpu: u32);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task), $cpu); body: $body
        }
    };
    // r73 kernel/sched/cputime.c:87, in irqtime_account_irq() from the {hard,soft}irq entry and
    // exit accounting (kernel/softirq.c:598,651,673,705; include/linux/hardirq.h:38,66) with
    // interrupts disabled. curr is current there, live while it runs; cpu is this CPU.
    (android_rvh_account_irq, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $cpu:ident, $delta:ident, $start:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_account_irq as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_account_irq; tracepoint: __tracepoint_android_rvh_account_irq;
            raw: ($task: *mut $crate::bindings::task_struct, $cpu: $crate::ffi::c_int, $delta: i64, $start: bool);
            safe: ($task: &$crate::task::Task, $cpu: i32, $delta: i64, $start: bool);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task), $cpu, $delta, $start); body: $body
        }
    };
    // r73 kernel/sched/core.c:10296, in cpu_cgroup_attach() (the cpu controller's ->attach,
    // called at kernel/cgroup/cgroup.c:2680 with tset->ssid set at :2678). cgroup_migrate_execute()
    // runs under cgroup_mutex with the threadgroups locked, which keep the taskset, its tasks and
    // their css live; sched_move_task() has already dropped each task's runqueue lock. Only the
    // taskset cursor is written, as by C's own iteration.
    (android_rvh_cpu_cgroup_attach, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $tset:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the taskset live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_cpu_cgroup_attach as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_cpu_cgroup_attach; tracepoint: __tracepoint_android_rvh_cpu_cgroup_attach;
            raw: ($tset: *mut $crate::bindings::cgroup_taskset);
            safe: ($tset: &$crate::cgroup::Taskset);
            valid: !$tset.is_null();
            convert: ($crate::cgroup::Taskset::from_raw($tset)); body: $body
        }
    };
    // r73 kernel/sched/core.c:10244, in cpu_cgroup_css_online() from online_css()
    // (kernel/cgroup/cgroup.c:5661, cgroup_mutex held, :5658): the css and its cgroup are live.
    // With CONFIG_UCLAMP_TASK_GROUP (GKI) the call also holds uclamp_mutex and an RCU read-side
    // section (core.c:10239-10240, scope guards), so the body must not sleep.
    (android_rvh_cpu_cgroup_online, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $css:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the css live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_cpu_cgroup_online as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_cpu_cgroup_online; tracepoint: __tracepoint_android_rvh_cpu_cgroup_online;
            raw: ($css: *mut $crate::bindings::cgroup_subsys_state);
            safe: ($css: &$crate::cgroup::Css);
            valid: !$css.is_null();
            convert: (&*$css.cast::<$crate::cgroup::Css>()); body: $body
        }
    };
    // r73 kernel/sched/core.c:10271, in cpu_cgroup_css_free() from css_free_rwork_fn()
    // (kernel/cgroup/cgroup.c:5507, a workqueue item). The css is embedded in its task_group,
    // which sched_unregister_group() has already queued for freeing with call_rcu()
    // (core.c:10054); the caller holds no RCU read-side section between that and the
    // tracepoint's preempt_disable(), so a grace period may end before the probe runs. C does
    // not keep the css live for the call: the row passes the address only (a raw `*mut Css`),
    // never a borrow.
    (android_vh_cpu_cgroup_css_free, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $css:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the address is passed on unread, with no liveness claim.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_cpu_cgroup_css_free as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_cpu_cgroup_css_free; tracepoint: __tracepoint_android_vh_cpu_cgroup_css_free;
            raw: ($css: *mut $crate::bindings::cgroup_subsys_state);
            safe: ($css: *mut $crate::cgroup::Css);
            valid: true;
            convert: ($css.cast::<$crate::cgroup::Css>()); body: $body
        }
    };
    // r73 kernel/sched/core.c:2188, in dequeue_task(), before the class's ->dequeue_task(). Every
    // caller holds rq->__lock and p is on rq: lockdep asserts it in update_rq_clock() (:895,
    // unless DEQUEUE_NOCLOCK, where the caller updated the clock under the same lock) and in
    // uclamp_rq_dec_id() (:1768). Direct callers: core.c:2275 (deactivate_task), :2281
    // (block_task), :2428 (task_rq_lock, :2422), :2915 (asserted, :2914), :7665 (__schedule,
    // :7759), :8361/:8367 (__task_rq_lock, :8312), :9034 (task_rq_lock, :9029), :10181
    // (task_rq_lock, :10172), :11840 (asserted, :11829); syscalls.c:105 (task_rq_lock, :82),
    // :739/:745 (task_rq_lock, :629); ext.c:4721, :5456 (scx_task_iter_next_locked()).
    (android_rvh_dequeue_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $task:ident, $flags:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above holds the runqueue lock and keeps the task live.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_dequeue_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_dequeue_task; tracepoint: __tracepoint_android_rvh_dequeue_task;
            raw: ($rq: *mut $crate::bindings::rq, $task: *mut $crate::bindings::task_struct, $flags: $crate::ffi::c_int);
            safe: ($rq: &$crate::sched::RqLocked, $task: &$crate::task::Task, $flags: i32);
            valid: !$rq.is_null() && !$task.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq), $crate::task::Task::from_raw($task), $flags); body: $body
        }
    };
    // r73 kernel/sched/core.c:2153, in enqueue_task(), before the class's ->enqueue_task(). Every
    // caller holds rq->__lock: lockdep asserts it in update_rq_clock() (:895, unless
    // ENQUEUE_NOCLOCK, where the caller updated the clock under the same lock) and in
    // uclamp_rq_inc_id() (:1728). Direct callers: core.c:2201 (activate_task), :2923 (asserted,
    // :2914), :4346 (__task_rq_lock, :4341), :7666 (__schedule, :7759), :8415 (__task_rq_lock,
    // :8312), :9041 (task_rq_lock, :9029), :10190 (task_rq_lock, :10172), :11852 (asserted,
    // :11849); syscalls.c:115 (task_rq_lock, :82), :766 (task_rq_lock, :629). The caller keeps
    // p live: it is being queued on rq under that lock.
    (android_rvh_enqueue_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident, $task:ident, $flags:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above holds the runqueue lock and keeps the task live.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_enqueue_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_enqueue_task; tracepoint: __tracepoint_android_rvh_enqueue_task;
            raw: ($rq: *mut $crate::bindings::rq, $task: *mut $crate::bindings::task_struct, $flags: $crate::ffi::c_int);
            safe: ($rq: &$crate::sched::RqLocked, $task: &$crate::task::Task, $flags: i32);
            valid: !$rq.is_null() && !$task.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq), $crate::task::Task::from_raw($task), $flags); body: $body
        }
    };
    // r73 kernel/sched/syscalls.c:1445, in do_sched_yield(), after the class's ->yield_task().
    // this_rq_lock_irq() (:1439) holds this CPU's runqueue lock with interrupts disabled until
    // rq_unlock_irq() (:1448).
    (android_rvh_do_sched_yield, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above holds the runqueue lock for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_do_sched_yield as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_do_sched_yield; tracepoint: __tracepoint_android_rvh_do_sched_yield;
            raw: ($rq: *mut $crate::bindings::rq);
            safe: ($rq: &$crate::sched::RqLocked);
            valid: !$rq.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq)); body: $body
        }
    };
    // r73 kernel/sched/core.c:5923, in finish_task_switch() for a TASK_DEAD prev, after the
    // runqueue lock is released (finish_lock_switch(), :5889) and with preemption still
    // disabled. The scheduler's reference keeps prev live until put_task_struct_rcu_user()
    // (:5928).
    (android_rvh_flush_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_flush_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_flush_task; tracepoint: __tracepoint_android_rvh_flush_task;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Task);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task)); body: $body
        }
    };
    // r73 kernel/sched/core.c:5480, in wake_up_new_task() under p->pi_lock (:5462) and the
    // task's runqueue lock (__task_rq_lock(), :5477), before activate_task(). The caller of
    // wake_up_new_task() owns the new task.
    (android_rvh_new_task_stats, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_new_task_stats as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_new_task_stats; tracepoint: __tracepoint_android_rvh_new_task_stats;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Task);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task)); body: $body
        }
    };
    // r73 kernel/sched/core.c:9521, in sched_cpu_dying(), the CPUHP_AP_SCHED_STARTING teardown
    // (kernel/cpu.c:2163) on the outgoing CPU with interrupts disabled, after its runqueue lock
    // is released (core.c:9519). cpu is a scalar.
    (android_rvh_sched_cpu_dying, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above passes only a scalar.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_cpu_dying as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_cpu_dying; tracepoint: __tracepoint_android_rvh_sched_cpu_dying;
            raw: ($cpu: $crate::ffi::c_int);
            safe: ($cpu: i32);
            valid: true;
            convert: ($cpu); body: $body
        }
    };
    // r73 kernel/sched/core.c:9445, in sched_cpu_starting(), the CPUHP_AP_SCHED_STARTING startup
    // (kernel/cpu.c:2162) on the incoming CPU with interrupts disabled. cpu is a scalar.
    (android_rvh_sched_cpu_starting, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above passes only a scalar.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_cpu_starting as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_cpu_starting; tracepoint: __tracepoint_android_rvh_sched_cpu_starting;
            raw: ($cpu: $crate::ffi::c_int);
            safe: ($cpu: i32);
            valid: true;
            convert: ($cpu); body: $body
        }
    };
    // r73 kernel/sched/core.c:6141, in sched_exec() with no lock held. cond is the stack local
    // initialized to false at :6139; no other CPU or probe reaches it.
    (android_rvh_sched_exec, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cond:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above owns the exclusive, initialized stack output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_exec as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_exec; tracepoint: __tracepoint_android_rvh_sched_exec;
            raw: ($cond: *mut bool);
            safe: ($cond: &mut bool);
            valid: !$cond.is_null();
            convert: (&mut *$cond); body: $body
        }
    };
    // r73 kernel/sched/core.c:5088, in __sched_fork(), called by sched_fork() (:5313) for the new
    // task that copy_process() owns, and by sched_init() (:9774) for current at boot, before any
    // module can attach. The new task is unpublished: copy_process()'s error path frees it
    // whatever its usage count (fork.c:2724), so the view offers no reference.
    (android_rvh_sched_fork_init, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_sched_fork_init as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_sched_fork_init; tracepoint: __tracepoint_android_rvh_sched_fork_init;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Unpublished);
            valid: !$task.is_null();
            convert: ($crate::task::Unpublished::from_raw($task)); body: $body
        }
    };
    // r73 kernel/sched/core.c:7832, in __schedule() with interrupts disabled (:7739) and this
    // CPU's runqueue lock held (rq_lock(), :7759; the paths in pick_next_task() and
    // find_proxy_task() that drop it take it again before returning, e.g. :7344). prev is
    // current; next is picked under the lock and stays queued on rq.
    (android_rvh_schedule, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $prev:ident, $next:ident, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above holds the runqueue lock and keeps both tasks live.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_schedule as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_schedule; tracepoint: __tracepoint_android_rvh_schedule;
            raw: ($prev: *mut $crate::bindings::task_struct, $next: *mut $crate::bindings::task_struct, $rq: *mut $crate::bindings::rq);
            safe: ($prev: &$crate::task::Task, $next: &$crate::task::Task, $rq: &$crate::sched::RqLocked);
            valid: !$prev.is_null() && !$next.is_null() && !$rq.is_null();
            convert: ($crate::task::Task::from_raw($prev), $crate::task::Task::from_raw($next), $crate::sched::RqLocked::from_raw($rq)); body: $body
        }
    };
    // r73 kernel/sched/core.c:6301, in sched_tick() from the tick interrupt (interrupts
    // disabled), with this CPU's runqueue lock held (rq_lock(), :6295, to rq_unlock(), :6312)
    // and the clock just updated (:6300).
    (android_rvh_tick_entry, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above holds the runqueue lock for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_tick_entry as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_tick_entry; tracepoint: __tracepoint_android_rvh_tick_entry;
            raw: ($rq: *mut $crate::bindings::rq);
            safe: ($rq: &$crate::sched::RqLocked);
            valid: !$rq.is_null();
            convert: ($crate::sched::RqLocked::from_raw($rq)); body: $body
        }
    };
    // r73 kernel/sched/core.c:4901, in try_to_wake_up() under p->pi_lock (scoped guard, :4792;
    // interrupts disabled) after p left its CPU (:4899). The waker keeps p live.
    (android_rvh_try_to_wake_up, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_try_to_wake_up as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_try_to_wake_up; tracepoint: __tracepoint_android_rvh_try_to_wake_up;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Task);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task)); body: $body
        }
    };
    // r73 kernel/sched/core.c:4546, in ttwu_queue_wakelist() (from try_to_wake_up(), :4887 and
    // via ttwu_queue() :4572, under p->pi_lock). cond is the stack local initialized to false at
    // :4544; no other CPU or probe reaches it. cpu is a scalar.
    (android_rvh_ttwu_cond, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $cpu:ident, $cond:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above owns the exclusive, initialized stack output.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_ttwu_cond as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_ttwu_cond; tracepoint: __tracepoint_android_rvh_ttwu_cond;
            raw: ($cpu: $crate::ffi::c_int, $cond: *mut bool);
            safe: ($cpu: i32, $cond: &mut bool);
            valid: !$cond.is_null();
            convert: ($cpu, &mut *$cond); body: $body
        }
    };
    // r73 kernel/sched/core.c:5460, at the start of wake_up_new_task() with no lock held. The
    // caller (kernel_clone()) owns the new task, which has not run yet and cannot exit.
    (android_rvh_wake_up_new_task, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps the task live for the call.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_wake_up_new_task as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_wake_up_new_task; tracepoint: __tracepoint_android_rvh_wake_up_new_task;
            raw: ($task: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Task);
            valid: !$task.is_null();
            convert: ($crate::task::Task::from_raw($task)); body: $body
        }
    };
    // r73 kernel/fork.c:1200, at the end of dup_task_struct(): tsk is the copy of orig that
    // copy_process() owns and has not published yet (its error path frees tsk whatever its usage
    // count, fork.c:2724, so tsk is an `Unpublished` view without references); orig is current.
    (android_vh_dup_task_struct, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident, $orig:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above keeps both tasks live for the call.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_dup_task_struct as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_dup_task_struct; tracepoint: __tracepoint_android_vh_dup_task_struct;
            raw: ($task: *mut $crate::bindings::task_struct, $orig: *mut $crate::bindings::task_struct);
            safe: ($task: &$crate::task::Unpublished, $orig: &$crate::task::Task);
            valid: !$task.is_null() && !$orig.is_null();
            convert: ($crate::task::Unpublished::from_raw($task), $crate::task::Task::from_raw($orig)); body: $body
        }
    };
    // r73 kernel/sched/core.c:6329, at the end of sched_tick() from the tick interrupt, after the
    // runqueue lock is released (rq_unlock(), :6312): an unlocked view of this CPU's runqueue.
    (android_vh_scheduler_tick, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $rq:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above passes a live runqueue, without its lock.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_scheduler_tick as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_scheduler_tick; tracepoint: __tracepoint_android_vh_scheduler_tick;
            raw: ($rq: *mut $crate::bindings::rq);
            safe: ($rq: &$crate::sched::Rq);
            valid: !$rq.is_null();
            convert: ($crate::sched::Rq::from_raw($rq)); body: $body
        }
    };
    // r73 kernel/sched/ext.c:4703, :4805 (scx_ops_disable_workfn()), :5283, :5482
    // (scx_ops_enable()), in process context. state is the int value of the new
    // enum scx_ops_enable_state, a scalar.
    (android_vh_scx_ops_enable_state, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $state:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above passes only a scalar.
            unsafe; [$($meta),*] $vis struct $name; normal android_vh_scx_ops_enable_state as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_vh_scx_ops_enable_state; tracepoint: __tracepoint_android_vh_scx_ops_enable_state;
            raw: ($state: $crate::ffi::c_int);
            safe: ($state: i32);
            valid: true;
            convert: ($state); body: $body
        }
    };
    // The prototype's argument is void *. r73 kernel/sched/core.c:6583 passes prev from
    // __schedule_bug() (current, from schedule_debug()), :9882 passes NULL from
    // __might_resched(). Both print a bug report and then dump_stack().
    (android_rvh_schedule_bug, [$($meta:meta),*] $vis:vis struct $name:ident as $id:ident;
     ($data:ident : &$data_ty:ty, $task:ident $(,)?), $body:tt) => {
        $crate::__lunar_native_hook! {
            // SAFETY: the catalogue contract above passes current or NULL.
            unsafe; [$($meta),*] $vis struct $name; restricted android_rvh_schedule_bug as $id;
            data: $data: $data_ty;
            iterator: __traceiter_android_rvh_schedule_bug; tracepoint: __tracepoint_android_rvh_schedule_bug;
            raw: ($task: *mut $crate::ffi::c_void);
            safe: ($task: Option<&$crate::task::Task>);
            valid: true;
            convert: (if $task.is_null() { None } else { Some($crate::task::Task::from_raw($task.cast())) }); body: $body
        }
    };
}

// SPDX-License-Identifier: GPL-2.0
//! The WALT hook entries whose arguments include objects without a lunar view, passed as raw
//! C pointers (compile-only, as the rows in main.rs).

lunar::branch! {
    android16_6_12 => {
        use core::sync::atomic::{
            AtomicU64,
            Ordering, //
        };
        use lunar::bindings::{
            cpuidle_device,
            freq_constraints,
            freq_qos_request,
            list_head,
            mutex,
            mutex_waiter,
            rq_flags,
            sched_entity,
            sched_group,
            task_struct, //
        };
        use lunar::cpufreq::Limit;
        use lunar::cpumask::Cpumask;
        use lunar::prelude::*;
        use lunar::sched::{
            Rq,
            RqLocked, //
        };
        use lunar::task::Task;

        /// The data of every row: a counter.
        type Rows = AtomicU64;

        fn add(data: &Rows, value: u64) {
            data.fetch_add(value, Ordering::Relaxed);
        }

        #[lunar::hook(android_rvh_check_preempt_wakeup_fair)]
        fn check_preempt_wakeup_fair(
            _: &Rows,
            rq: &RqLocked,
            task: &Task,
            preempt: &mut bool,
            nopreempt: &mut bool,
            _wake_flags: c_int,
            _se: *mut sched_entity,
            _pse: *mut sched_entity,
        ) {
            *preempt = task.priority() < rq.curr().priority();
            *nopreempt = !*preempt;
        }

        #[lunar::hook(android_rvh_find_busiest_queue)]
        fn find_busiest_queue(
            data: &Rows,
            _dst_cpu: c_int,
            _group: *mut sched_group,
            cpus: &Cpumask,
            busiest: &mut Option<&'static Rq>,
            _done: &mut c_int,
        ) {
            add(data, cpus.weight().into());
            if let Some(rq) = busiest {
                add(data, rq.nr_running().into());
            }
        }

        #[lunar::hook(android_rvh_replace_next_task_fair)]
        fn replace_next_task_fair(
            data: &Rows,
            rq: &RqLocked,
            _next: *mut *mut task_struct,
            prev: &Task,
        ) {
            if prev.is_current() {
                add(data, rq.cfs_tasks().count() as u64);
            }
        }

        #[lunar::hook(android_rvh_sched_newidle_balance)]
        fn sched_newidle_balance(
            _: &Rows,
            rq: &RqLocked,
            _rf: *mut rq_flags,
            pulled: &mut c_int,
            done: &mut c_int,
        ) {
            *pulled = 0;
            *done = rq.rd().overloaded().into();
        }

        #[lunar::hook(android_vh_cpu_idle_enter)]
        fn cpu_idle_enter(data: &Rows, state: c_int, _dev: *mut cpuidle_device) {
            add(data, state.max(0) as u64);
        }

        #[lunar::hook(android_vh_cpu_idle_exit)]
        fn cpu_idle_exit(data: &Rows, state: c_int, _dev: *mut cpuidle_device) {
            add(data, state as u64);
        }

        #[lunar::hook(android_vh_freq_qos_add_request)]
        fn freq_qos_add_request(
            data: &Rows,
            _qos: *mut freq_constraints,
            _req: *mut freq_qos_request,
            kind: Option<Limit>,
            value: c_int,
            _ret: c_int,
        ) {
            if let Some(Limit::Minimum) = kind {
                add(data, value as u64);
            }
        }

        #[lunar::hook(android_vh_freq_qos_update_request)]
        fn freq_qos_update_request(data: &Rows, _req: *mut freq_qos_request, value: c_int) {
            add(data, value as u64);
        }

        #[lunar::hook(android_vh_freq_qos_remove_request)]
        fn freq_qos_remove_request(data: &Rows, _req: *mut freq_qos_request) {
            add(data, 1);
        }

        #[lunar::hook(android_vh_alter_mutex_list_add)]
        fn alter_mutex_list_add(
            data: &Rows,
            _lock: *mut mutex,
            _waiter: *mut mutex_waiter,
            _list: *mut list_head,
            _already_on_list: *mut bool,
        ) {
            add(data, 1);
        }
    }
    android17_6_18 => {}
}

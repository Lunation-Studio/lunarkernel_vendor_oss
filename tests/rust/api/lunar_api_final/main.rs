// SPDX-License-Identifier: GPL-2.0

//! The `module!` form with restricted hooks and `modinfo`, with the default author and license.
//!
//! The module declares the restricted hook `android_rvh_sched_fork`, but its
//! `RestrictedModule::active` returns false: nothing registers, nothing pins the module, and
//! `rmmod lunar_api_final` works, which the QEMU section in tests/compare/rust/lunar_api checks
//! before it loads the module again. `modinfo` shows `softdep=pre: lunar_api`.
//!
//! On 6.12 it also declares, without attaching them, the hook catalogue rows that WALT
//! registers, so that the compiler checks each of their prototypes: the scheduler-core rows and
//! the scheduler, preemption, idle, frequency QoS, mutex and binder rows (`walt_rows`);
//! `tests/rust/vh` attaches `android_rvh_tick_entry`.

#![forbid(unsafe_code)]

use core::hint::black_box;
use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::prelude::*;
use lunar::task::{
    Task,
    Unpublished, //
};
use lunar::vendor_hook::RestrictedModule;

// WALT hook entries with raw C pointer arguments (6.12, compile-only; see the end of the file).
mod ffi;

lunar::module! {
    type: ApiFinal,
    name: "lunar_api_final",
    description: "Lunar interface check: restricted hooks that a module leaves unregistered",
    restricted_hooks: [sched_fork => &FORKS],
    restricted_failure: disable,
    modinfo: [softdep = "pre: lunar_api"],
}

struct Forks(AtomicU64);

static FORKS: Forks = Forks(AtomicU64::new(0));

/// `android_rvh_sched_fork(struct task_struct *p)`.
#[lunar::hook(android_rvh_sched_fork)]
fn sched_fork(data: &Forks, task: &Unpublished) {
    black_box(task.priority());
    data.0.fetch_add(1, Ordering::Relaxed);
}

// Built, not attached: a restricted hook attaches for good through `module!`, and these are not
// in its list.
lunar::branch! {
    android16_6_12 => {
        use lunar::cgroup::{
            Css,
            Taskset, //
        };
        use lunar::sched::{
            Rq,
            RqLocked, //
        };

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh___set_task_cpu)]
        fn __set_task_cpu(_: &(), task: &Unpublished, cpu: u32) {
            black_box((task.priority(), cpu));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_set_task_cpu)]
        fn set_task_cpu(_: &(), task: &Task, cpu: u32) {
            black_box((task.wake_cpu(), cpu));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_account_irq)]
        fn account_irq(_: &(), task: &Task, cpu: i32, delta: i64, start: bool) {
            black_box((task.is_current(), cpu, delta, start));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_cpu_cgroup_attach)]
        fn cpu_cgroup_attach(_: &(), tset: &Taskset) {
            black_box(tset.tasks().count());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_cpu_cgroup_online)]
        fn cpu_cgroup_online(_: &(), css: &Css) {
            let mut buf = [0; 16];
            black_box(css.kernfs_path(&mut buf).is_some());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_vh_cpu_cgroup_css_free)]
        fn cpu_cgroup_css_free(_: &(), css: *mut Css) {
            black_box(css);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_dequeue_task)]
        fn dequeue_task(_: &(), rq: &RqLocked, task: &Task, flags: i32) {
            black_box((rq.clock_task(), rq.cfs_tasks().count(), task.on_rq(), flags));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_enqueue_task)]
        fn enqueue_task(_: &(), rq: &RqLocked, task: &Task, flags: i32) {
            black_box((rq.clock(), rq.curr().is_current(), task.class(), flags));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_do_sched_yield)]
        fn do_sched_yield(_: &(), rq: &RqLocked) {
            black_box(rq.nr_running());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_flush_task)]
        fn flush_task(_: &(), task: &Task) {
            black_box(task.pid());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_new_task_stats)]
        fn new_task_stats(_: &(), task: &Task) {
            black_box(task.nr_cpus_allowed());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_sched_cpu_dying)]
        fn sched_cpu_dying(_: &(), cpu: i32) {
            black_box(cpu);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_sched_cpu_starting)]
        fn sched_cpu_starting(_: &(), cpu: i32) {
            black_box(cpu);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_sched_exec)]
        fn sched_exec(_: &(), cond: &mut bool) {
            *cond = black_box(false);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_sched_fork_init)]
        fn sched_fork_init(_: &(), task: &Unpublished) {
            black_box(task.priority());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_schedule)]
        fn schedule(_: &(), prev: &Task, next: &Task, rq: &RqLocked) {
            black_box((prev.is_current(), next.cpu(), rq.cpu()));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_try_to_wake_up)]
        fn try_to_wake_up(_: &(), task: &Task) {
            black_box(task.in_iowait());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_ttwu_cond)]
        fn ttwu_cond(_: &(), cpu: i32, cond: &mut bool) {
            *cond = black_box(cpu < 0);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_wake_up_new_task)]
        fn wake_up_new_task(_: &(), task: &Task) {
            black_box(task.cpus_ptr().weight());
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_vh_dup_task_struct)]
        fn dup_task_struct(_: &(), task: &Unpublished, orig: &Task) {
            black_box((task.as_ptr(), orig.is_current()));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_vh_scheduler_tick)]
        fn scheduler_tick(_: &(), rq: &Rq) {
            black_box((rq.cpu(), rq.cfs_nr_running(), rq.capacity()));
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_vh_scx_ops_enable_state)]
        fn scx_ops_enable_state(_: &(), state: i32) {
            black_box(state);
        }

        #[allow(dead_code, reason = "compile coverage of the catalogue entry")]
        #[lunar::hook(android_rvh_schedule_bug)]
        fn schedule_bug(_: &(), task: Option<&Task>) {
            black_box(task.map(Task::is_current));
        }
    }
    android17_6_18 => {}
}

struct ApiFinal;

impl Module for ApiFinal {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        pr_info!("ok\n");
        Ok(ApiFinal)
    }
}

impl RestrictedModule for ApiFinal {
    fn active(&self) -> bool {
        false
    }

    fn disable(&mut self) {}
}

// The scheduler, preemption, idle, frequency QoS and mutex hooks that WALT registers, each
// declared once so that the build checks its prototype; the entries with raw C pointer arguments
// are in ffi/. They are compile-only: none is attached (the restricted ones are not in
// `restricted_hooks`, and `active` is false anyway). 6.12 only: no 6.18 feature uses these
// entries yet, so the 6.18 bindings do not have their iterators.
lunar::branch! {
    android16_6_12 => {
        mod walt_rows {
            use core::sync::atomic::{
                AtomicU64,
                Ordering, //
            };
            #[cfg(CONFIG_ANDROID_BINDER_IPC)]
            use lunar::binder::Transaction;
            use core::num::NonZeroUsize;
            use lunar::cpu::{
                CapacitySlot,
                IlbSlot,
                PossibleCpu,
                Slot, //
            };
            use lunar::cpumask::Cpumask;
            use lunar::prelude::*;
            use lunar::sched::{
                RootDomain,
                Rq,
                RqLocked, //
            };
            use lunar::task::Task;

            /// The data of every row: a counter.
            type Rows = AtomicU64;

            fn add(data: &Rows, value: u64) {
                data.fetch_add(value, Ordering::Relaxed);
            }

            // kernel/sched/fair.c

            #[lunar::hook(android_rvh_update_cpu_capacity)]
            fn update_cpu_capacity(_: &Rows, _cpu: c_int, capacity: &mut CapacitySlot) {
                // Halved, and still nonzero: C divides by it.
                let half = NonZeroUsize::new(capacity.get().get() / 2);
                capacity.set(half.unwrap_or(NonZeroUsize::MIN));
            }

            #[lunar::hook(android_rvh_update_misfit_status)]
            fn update_misfit_status(data: &Rows, task: Option<&Task>, rq: &RqLocked, update: &mut bool) {
                add(data, rq.clock());
                *update = task.is_some();
            }

            #[lunar::hook(android_rvh_can_migrate_task)]
            fn can_migrate_task(_: &Rows, task: &Task, dst_cpu: c_int, can: &mut c_int) {
                if task.nr_cpus_allowed() == 1 && task.cpu() as c_int != dst_cpu {
                    *can = 0;
                }
            }

            #[lunar::hook(android_rvh_find_new_ilb)]
            fn find_new_ilb(data: &Rows, idle: &Cpumask, _new_ilb: &mut IlbSlot) {
                add(data, idle.weight().into());
            }

            #[lunar::hook(android_rvh_sched_nohz_balancer_kick)]
            fn sched_nohz_balancer_kick(_: &Rows, rq: &Rq, _flags: &mut c_uint, done: &mut c_int) {
                *done = (rq.nr_running() < 2).into();
            }

            #[lunar::hook(android_rvh_select_task_rq_fair)]
            fn select_task_rq_fair(
                _: &Rows,
                task: &Task,
                prev_cpu: c_int,
                _sd_flag: c_int,
                _wake_flags: c_int,
                new_cpu: &mut Slot,
            ) {
                // Only a possible CPU can go back to C.
                let prev = PossibleCpu::new(prev_cpu as u32);
                if let (1, Some(prev)) = (task.nr_cpus_allowed(), prev) {
                    new_cpu.set(prev);
                }
            }

            /// `sched_overutilized_tp(struct root_domain *rd, bool overutilized)`.
            #[lunar::hook(sched_overutilized_tp)]
            fn sched_overutilized_tp(data: &Rows, rd: &RootDomain, overutilized: bool) {
                if overutilized {
                    add(data, rd.span().weight().into());
                }
            }

            // kernel/sched/rt.c

            #[lunar::hook(android_rvh_find_lowest_rq)]
            fn find_lowest_rq(
                _: &Rows,
                sched_ctx: &Task,
                exec_ctx: Option<&Task>,
                mask: &mut Cpumask,
                _ret: c_int,
                _lowest_cpu: &mut Slot,
            ) {
                if exec_ctx.is_none() {
                    let _ = mask.and_with(sched_ctx.cpus_ptr());
                }
            }

            #[lunar::hook(android_rvh_rto_next_cpu)]
            fn rto_next_cpu(data: &Rows, _rto_cpu: c_int, mask: &Cpumask, _cpu: &mut c_int) {
                add(data, mask.weight().into());
            }

            #[lunar::hook(android_rvh_select_task_rq_rt)]
            fn select_task_rq_rt(
                _: &Rows,
                _task: &Task,
                prev_cpu: c_int,
                _sd_flag: c_int,
                _wake_flags: c_int,
                new_cpu: &mut Slot,
            ) {
                // Fill in a CPU only when nothing picked one yet.
                if let (None, Some(prev)) = (new_cpu.get(), PossibleCpu::new(prev_cpu as u32)) {
                    new_cpu.set(prev);
                }
            }

            // Topology, capacity and placement.

            #[lunar::hook(android_rvh_build_perf_domains)]
            fn build_perf_domains(_: &Rows, eas_check: &mut bool) {
                *eas_check = true;
            }

            #[lunar::hook(android_rvh_update_thermal_stats)]
            fn update_thermal_stats(data: &Rows, cpu: c_int) {
                add(data, cpu as u64);
            }

            #[lunar::hook(android_vh_update_topology_flags_workfn)]
            fn update_topology_flags_workfn(data: &Rows, _: ()) {
                add(data, 1);
            }

            #[lunar::hook(android_rvh_get_nohz_timer_target)]
            fn get_nohz_timer_target(_: &Rows, _cpu: &mut Slot, done: &mut bool) {
                *done = false;
            }

            #[lunar::hook(android_rvh_is_cpu_allowed)]
            fn is_cpu_allowed(_: &Rows, task: &Task, _cpu: c_int, allowed: &mut bool) {
                *allowed = !task.is_frozen();
            }

            #[lunar::hook(android_rvh_set_cpus_allowed_by_task)]
            fn set_cpus_allowed_by_task(
                _: &Rows,
                valid: &Cpumask,
                new: &Cpumask,
                _task: &Task,
                _dest_cpu: &mut c_uint,
            ) {
                let _ = valid.intersects(new);
            }

            // Preemption and IRQ toggles: only this CPU's plain data.

            #[lunar::hook(android_rvh_preempt_disable)]
            fn preempt_disable(data: &Rows, _ip: c_ulong, _parent_ip: c_ulong) {
                add(data, 1);
            }

            #[lunar::hook(android_rvh_preempt_enable)]
            fn preempt_enable(data: &Rows, _ip: c_ulong, _parent_ip: c_ulong) {
                add(data, 1);
            }

            #[lunar::hook(android_rvh_irqs_disable)]
            fn irqs_disable(data: &Rows, _ip: c_ulong, _parent_ip: c_ulong) {
                add(data, 1);
            }

            #[lunar::hook(android_rvh_irqs_enable)]
            fn irqs_enable(data: &Rows, _ip: c_ulong, _parent_ip: c_ulong) {
                add(data, 1);
            }

            // Idle, frequency QoS, mutex and binder.

            #[cfg(CONFIG_ANDROID_BINDER_IPC)]
            #[lunar::hook(android_vh_binder_restore_priority)]
            fn binder_restore_priority(data: &Rows, t: Option<&Transaction>) {
                if t.is_some_and(|t| !t.oneway()) {
                    add(data, 1);
                }
            }
        }
    }
    android17_6_18 => {}
}

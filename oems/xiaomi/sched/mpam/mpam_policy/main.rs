// SPDX-License-Identifier: GPL-2.0-only

//! Xiaomi cgroup and fork PARTID policy.

#![deny(unsafe_code)]

use lunar::{
    cgroup::{
        Subsys,
        Taskset, //
    },
    prelude::*,
    sync::rcu,
    task::{
        self,
        Task, //
    },
    vendor_hook::{
        Registration,
        RestrictedModule, //
    }, //
};

mod ffi;

#[path = "../common/mod.rs"]
mod common;

lunar::module! {
    type: MpamPolicy,
    name: "mpam_policy",
    description: "Xiaomi MPAM scheduler and CPU cgroup policy",
    restricted_hooks: [sched_fork => &()],
    restricted_failure: disable,
    modinfo: [softdep = "pre: mpam_arch"],
}

const DEFAULT_PARTID: u32 = 16;

const TOP_APP_PARTID: u32 = 17;

/// The policy's vendor hooks. Fields drop in declaration order, so the switch hook detaches
/// before the attach hook, as in the C rollback: no context switch keeps programming a PARTID
/// that cgroup attach has stopped updating.
struct Hooks {
    _switch: Registration<is_fpsimd_save::Hook>,
    _attach: Registration<cgroup_attach::Hook>,
}

lunar::oem_slot! {
    /// The task's PARTID, which mpam_arch owns and applies.
    static SLOT = task_struct.android_oem_data1[5];
}

/// `android_vh_cgroup_attach(struct cgroup_subsys *ss, struct cgroup_taskset *tset)`.
#[lunar::hook(android_vh_cgroup_attach)]
fn cgroup_attach(_: &(), subsys: &Subsys, taskset: &Taskset) {
    if !subsys.is_cpu() {
        return;
    }
    let mut tasks = taskset.tasks();
    let Some((first, css)) = tasks.next() else {
        return;
    };
    let mut path = [0; 50];
    let partid = attach_partid(css.kernfs_path(&mut path).unwrap_or_default());
    ffi::set_task_partid(first, partid);
    for (task, _) in tasks {
        ffi::set_task_partid(task, partid);
    }
}

/// `android_rvh_sched_fork(struct task_struct *p)`.
#[lunar::hook(android_rvh_sched_fork)]
fn sched_fork(_: &(), task: &task::Unpublished) {
    let partid = fork_partid(SLOT.get_unpublished(task) as u32);
    SLOT.set_unpublished(task, u64::from(partid));
}

/// `android_vh_is_fpsimd_save(struct task_struct *prev, struct task_struct *next)`.
#[lunar::hook(android_vh_is_fpsimd_save)]
fn is_fpsimd_save(_: &(), _prev: &Task, next: &Task) {
    ffi::sync_task(next);
}

fn attach_partid(path: &[u8]) -> u32 {
    if path == b"/top-app" {
        TOP_APP_PARTID
    } else {
        DEFAULT_PARTID
    }
}

fn fork_partid(inherited: u32) -> u32 {
    if inherited == 0 {
        DEFAULT_PARTID
    } else {
        inherited
    }
}

struct MpamPolicy {
    hooks: Option<Hooks>,
}

impl Module for MpamPolicy {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        if !ffi::arch_initialized() {
            return Ok(Self { hooks: None });
        }
        let attach = cgroup_attach::register(&())?;
        let switch = is_fpsimd_save::register(&())?;
        Ok(Self {
            hooks: Some(Hooks {
                _switch: switch,
                _attach: attach,
            }),
        })
    }
}

impl RestrictedModule for MpamPolicy {
    /// Nothing registers, and nothing pins the module, when mpam_arch found no MPAM.
    fn active(&self) -> bool {
        self.hooks.is_some()
    }

    fn disable(&mut self) {
        self.hooks = None;
    }

    fn after_restricted(&mut self) -> Result {
        let rcu = rcu::read_lock();
        for task in task::processes(&rcu).flat_map(|leader| leader.threads(&rcu)) {
            ffi::set_task_partid(task, DEFAULT_PARTID);
        }
        Ok(())
    }
}

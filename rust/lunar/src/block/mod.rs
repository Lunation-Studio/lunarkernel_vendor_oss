// SPDX-License-Identifier: GPL-2.0

//! blk-mq elevator registration and callback-scoped block objects.

#[cfg(all(CONFIG_BLK_CGROUP, CONFIG_CGROUPS))]
pub mod blkcg;
mod elevator;
mod views;

pub use elevator::{
    Context,
    ElevatorOps,
    Incoming,
    Registration,
    Table, //
};
pub use views::{
    AllocData,
    Bio,
    HardwareContext,
    Queue,
    Request, //
};

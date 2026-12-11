// SPDX-License-Identifier: GPL-2.0

//! blk-mq elevator registration, callback-scoped block objects and, with
//! `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`, block devices opened by path ([`io`]) and extent
//! writeback on them ([`extent`]).

#[cfg(all(CONFIG_BLK_CGROUP, CONFIG_CGROUPS))]
pub mod blkcg;
mod device;
mod elevator;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
pub mod extent;
#[cfg(CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO)]
pub mod io;
pub mod ufs;
mod views;

pub use device::BlockDevice;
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
    DataOp,
    HardwareContext,
    Queue,
    Request, //
};

crate::branch! {
    android16_6_12 => {}
    android17_6_18 => {
        pub use crate::block_abi::is_sync_read;
    }
}

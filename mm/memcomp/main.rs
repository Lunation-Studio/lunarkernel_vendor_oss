// SPDX-License-Identifier: GPL-2.0-only

//! memcomp: a storage engine behind the zram0 swap device.
//!
//! The engine keeps what zram0 stores for each swap slot: same-filled values, compressed objects
//! in zsmalloc and, later, objects packed onto a backing device. The swap slot stays the token,
//! so the swap core, the KMI and `SwapTotal` do not change. `engine/` holds the rules and
//! reaches the kernel only through its `Env` traits, so its tests run on the host; `ffi/` is
//! the kernel side, which the zram host calls through `<lunar/memcomp.h>`.

#![deny(unsafe_code)]

use lunar::module::{
    Forever,
    PermanentModule, //
};
use lunar::prelude::*;
use lunar::vendor_hook::Permanent;

mod ffi;

#[expect(
    dead_code,
    reason = "discard is for a later segment; without the writeback or the direct option their \
              paths are left unused too"
)]
mod engine;
mod nodes;

#[cfg(CONFIG_LUNAR_MM_MEMCOMP_DEBUG)]
mod debug;

#[cfg(CONFIG_LUNAR_MM_MEMCOMP_DIRECT)]
mod direct;

lunar::module! {
    type: Memcomp,
    name: "memcomp",
    description: "memcomp storage engine for zram swap slots",
    permanent: true,
}

/// The module: the node directories and the offline hook stay for good.
struct Memcomp {
    _nodes: nodes::sysfs::Nodes,
    _offline: Permanent<ffi::OfflineHook>,
}

impl PermanentModule for Memcomp {
    fn init(_module: &'static ThisModule, forever: Forever) -> Result<Self> {
        ffi::init()?;
        let nodes = nodes::sysfs::register()?;
        let offline = ffi::attach(forever)?;
        #[cfg(CONFIG_LUNAR_MM_MEMCOMP_DEBUG)]
        ffi::debug::register();
        ffi::ready();
        // The swap hooks cannot be detached: the last step, after which init returns Ok.
        #[cfg(CONFIG_LUNAR_MM_MEMCOMP_DIRECT)]
        ffi::direct::attach();
        Ok(Memcomp {
            _nodes: nodes,
            _offline: offline,
        })
    }
}

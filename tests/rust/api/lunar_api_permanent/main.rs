// SPDX-License-Identifier: GPL-2.0

//! A module declared with `permanent: true`, which can never be unloaded.
//!
//! At load time it attaches permanent vendor hooks: it detaches one and attaches it again with
//! the same data, checks that other data gets `EBUSY`, and keeps the rwsem hook of the branch
//! (`lunar::branch!`) attached; that hook runs on every rwsem lock or release, and
//! `/proc/lunar_api_permanent/hits` shows `waits=<n> locks=<n>`, its count and that of the
//! read-wait hook. It prints `lunar_api_permanent: ok`. The QEMU section in
//! tests/compare/rust/lunar_api checks that `/proc/modules` lists it as `[permanent]` and `Live`,
//! that the lock count grows, and that `rmmod` fails; `modinfo` shows `built_with=DDK`.
//! tests/rust/api_builtin builds the same skeleton into the kernel.

#![forbid(unsafe_code)]

use core::sync::atomic::{
    AtomicU64,
    Ordering, //
};
use lunar::module::{
    Forever,
    PermanentModule, //
};
use lunar::prelude::*;
use lunar::procfs::{
    seq_print,
    Dir,
    ProcFile,
    SeqFile, //
};
use lunar::vendor_hook::Permanent;

use ffi::{
    binder_preset,
    rwsem_read_wait_start,
    rwsem_release, //
};

mod ffi;

lunar::module! {
    type: ApiPermanent,
    name: "lunar_api_permanent",
    description: "Lunar interface check: a module that can never be unloaded",
    permanent: true,
    modinfo: [built_with = "DDK"],
}

struct Hits(AtomicU64);

/// `/proc/lunar_api_permanent/hits`: how often the read-wait and lock hooks have run.
struct HitsFile;

impl ProcFile for HitsFile {
    fn show(&self, seq: &SeqFile) -> Result {
        let waits = WAITS.0.load(Ordering::Relaxed);
        let locks = LOCKS.0.load(Ordering::Relaxed);
        seq_print!(seq, "waits={} locks={}\n", waits, locks);
        Ok(())
    }
}

static WAITS: Hits = Hits(AtomicU64::new(0));
static OTHER: Hits = Hits(AtomicU64::new(0));
static PRESETS: Hits = Hits(AtomicU64::new(0));
static LOCKS: Hits = Hits(AtomicU64::new(0));

static HITS_FILE: HitsFile = HitsFile;

lunar::proc! {
    PROC_NODES {
        dir: lunar_api_permanent,
        hits {
            file: HitsFile,
            data: &HITS_FILE,
            perm: read_only,
        },
    },
}

struct ApiPermanent {
    _proc: Dir,
    _wait: Permanent<rwsem_read_wait_start::Hook>,
    _lock: Permanent<rwsem_release::Hook>,
}

impl PermanentModule for ApiPermanent {
    fn init(_module: &'static ThisModule, forever: Forever) -> Result<Self> {
        let proc = PROC_NODES.register()?;
        drop(rwsem_read_wait_start::register_permanent(&WAITS, forever)?);
        let wait = rwsem_read_wait_start::register_permanent(&WAITS, forever)?;
        if rwsem_read_wait_start::register_permanent(&OTHER, forever).err() != Some(EBUSY) {
            return Err(EINVAL);
        }
        drop(binder_preset::register_permanent(&PRESETS, forever)?);
        let lock = rwsem_release::register_permanent(&LOCKS, forever)?;
        pr_info!("ok\n");
        Ok(Self {
            _proc: proc,
            _wait: wait,
            _lock: lock,
        })
    }
}

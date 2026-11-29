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
//! tests/rust/lunar_api_builtin builds the same skeleton into the kernel.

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

lunar::module! {
    type: LunarApiPermanent,
    name: "lunar_api_permanent",
    authors: ["LunarKernel Developers"],
    description: "Lunar interface check: a module that can never be unloaded",
    license: "GPL",
    permanent: true,
    modinfo: [built_with = "DDK"],
}

struct Hits(AtomicU64);

static WAITS: Hits = Hits(AtomicU64::new(0));
static OTHER: Hits = Hits(AtomicU64::new(0));
static PRESETS: Hits = Hits(AtomicU64::new(0));
static LOCKS: Hits = Hits(AtomicU64::new(0));

// The hooks pass C objects as raw pointers; the handlers leave their type to the hook table.
fn on_rwsem<S>(data: &Hits, _sem: *mut S) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

lunar::vendor_hook! {
    /// `android_vh_rwsem_read_wait_start(struct rw_semaphore *sem)`.
    permanent struct ReadWait: android_vh_rwsem_read_wait_start(data: &Hits, sem) => on_rwsem;
}

fn on_preset<H, M, P>(data: &Hits, _head: *mut H, _lock: *mut M, _proc: *mut P) {
    data.0.fetch_add(1, Ordering::Relaxed);
}

lunar::vendor_hook! {
    /// `android_vh_binder_preset(struct hlist_head *hhead, struct mutex *lock,
    /// struct binder_proc *proc)`.
    permanent struct Preset: android_vh_binder_preset as lunar_api_preset(data: &Hits, head, lock, proc)
        => on_preset;
}

lunar::branch! {
    android16_6_12 => {
        fn on_record<S>(data: &Hits, _sem: *mut S, _jiffies: c_ulong) {
            data.0.fetch_add(1, Ordering::Relaxed);
        }

        lunar::vendor_hook! {
            /// `android_vh_record_rwsem_lock_starttime(struct rw_semaphore *sem,
            /// unsigned long settime_jiffies)`.
            permanent struct Lock: android_vh_record_rwsem_lock_starttime(data: &Hits, sem, jiffies)
                => on_record;
        }
    }
    android17_6_18 => {
        lunar::vendor_hook! {
            /// `android_vh_rwsem_lock_released(struct rw_semaphore *sem)`.
            permanent struct Lock: android_vh_rwsem_lock_released(data: &Hits, sem) => on_rwsem;
        }
    }
}

/// `/proc/lunar_api_permanent/hits`: how often the read-wait and lock hooks have run.
struct HitsFile;

static HITS_FILE: HitsFile = HitsFile;

impl ProcFile for HitsFile {
    fn show(&self, seq: &SeqFile) -> Result {
        let waits = WAITS.0.load(Ordering::Relaxed);
        let locks = LOCKS.0.load(Ordering::Relaxed);
        seq_print!(seq, "waits={} locks={}\n", waits, locks);
        Ok(())
    }
}

struct LunarApiPermanent {
    _proc: Dir,
    _wait: Permanent<ReadWait>,
    _lock: Permanent<Lock>,
}

impl PermanentModule for LunarApiPermanent {
    fn init(_module: &'static ThisModule, forever: Forever) -> Result<Self> {
        let mut proc = Dir::new(c_str!("lunar_api_permanent"))?;
        proc.add_file(c_str!("hits"), 0o444, &HITS_FILE)?;
        drop(Permanent::<ReadWait>::register(&WAITS, forever)?);
        let wait = Permanent::<ReadWait>::register(&WAITS, forever)?;
        if Permanent::<ReadWait>::register(&OTHER, forever).err() != Some(EBUSY) {
            return Err(EINVAL);
        }
        drop(Permanent::<Preset>::register(&PRESETS, forever)?);
        let lock = Permanent::<Lock>::register(&LOCKS, forever)?;
        pr_info!("ok\n");
        Ok(Self {
            _proc: proc,
            _wait: wait,
            _lock: lock,
        })
    }
}

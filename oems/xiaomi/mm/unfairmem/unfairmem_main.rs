// SPDX-License-Identifier: GPL-2.0

#![forbid(unsafe_code)]

//! unfairmem: the Xiaomi popsicle stock module of the same name, rewritten in Rust.
//!
//! The behaviour follows the module in popsicle OS4.0.0.44. Two vendor hooks:
//!
//! - `android_vh_get_page_wmark` (the zone watermark of each allocation attempt in
//!   `get_page_from_freelist()`): for a task on the scene list while the boost flag is 1 or 2,
//!   the watermark drops by a quarter (flag 1) or an eighth (flag 2); for every other task it
//!   rises by an eighth.
//! - `android_vh_shrink_slab_bypass`: a task on the scene list (same flag condition) skips slab
//!   shrinking.
//!
//! User space sets the flag and the list through `/proc/mi_mem_engine/scene_tid` and the
//! surfaceflinger PID through `/proc/mi_mem_engine/sf_pid`, using lunar procfs with the stock
//! formats and kernel C parsers.
//!
//! Deliberate fix: in the stock module a write of flag 1 or 2 always leaves slot 0 at 0, and the
//! list is searched up to its first 0, so no task is ever on the list and the boost never takes
//! effect. The older MiCode source (bixi-v-oss `mi_mem_engine/unfairmem.c`) shows the intent:
//! the list is the written PIDs plus the surfaceflinger PID. A flag 1 or 2 write now packs the
//! list from slot 0: the surfaceflinger PID first (if set), then the written nonzero PIDs, the
//! rest 0. The search and the `scene_tid` read still stop at the first 0. The list takes
//! `sf_pid` at the time of the write: after a new `sf_pid`, write `scene_tid` again. Writers are
//! serialized by a mutex in the lunar layer; the hooks read without a lock, as in stock. PIDs
//! are parsed with `%d` as in stock (no overflow check).
//!
//! With core/ctx, the list is also mirrored into the scene hint of each listed thread
//! (`lunar::core::ctx::Hint::Scene`), after every `scene_tid` write that takes the lock. The hooks
//! still use the list itself. The written IDs are looked up in the writer's PID namespace
//! (`Task::by_vpid`), while the hooks compare initial-namespace TIDs; the Android writers run in
//! the initial namespace, where both are the same. A TID that has no thread at write time gets
//! the boost but not the hint until the next write. The hint stays with the thread, the boost
//! with the TID. A non-leader thread that execs takes over the leader's TID: until the next
//! write it has the boost of a listed leader TID but not its hint. It also keeps the hint of its
//! own listed TID without the boost, and a later write cannot clear it through that old TID, which
//! no longer names a thread: the hint stays until the thread exits, the module unloads, or a
//! write lists the leader TID and a later one drops it.

use core::sync::atomic::{
    AtomicI32,
    Ordering, //
};
use kernel::{
    c_str,
    error::code::ENOSPC, //
};
#[cfg(CONFIG_LUNAR_CORE_CTX)]
use lunar::core::ctx;
use lunar::ffi::{
    c_int,
    c_ulong, //
};
use lunar::parse;
use lunar::prelude::*;
use lunar::procfs::{
    self,
    Dir,
    ProcFile,
    WriteData, //
};
use lunar::sync::StaticMutex;
use lunar::task;
use lunar::vendor_hook::Registration;

lunar::module! {
    type: Unfairmem,
    name: "unfairmem",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi scene watermark and slab boost (/proc/mi_mem_engine), in Rust",
    license: "GPL",
}

/// Serializes proc writers while keeping the existing atomic, unlocked readers.
static WRITE_LOCK: StaticMutex<()> = StaticMutex::new(());

/// Number of PID slots.
const PIDS: usize = 6;

/// The scene state. The stock module keeps it in plain globals and reads it without a lock.
struct Scene {
    /// `boost_flag`: 1 or 2 turns the scene list on.
    flag: AtomicI32,
    /// `pid_array`: searched up to the first 0.
    pids: [AtomicI32; PIDS],
    /// `msf_pid`: the surfaceflinger PID.
    sf_pid: AtomicI32,
}

static SCENE: Scene = Scene {
    flag: AtomicI32::new(0),
    pids: [const { AtomicI32::new(0) }; PIDS],
    sf_pid: AtomicI32::new(0),
};

impl Scene {
    /// The flag if it is 1 or 2 and the current task is on the list.
    fn hit(&self) -> Option<i32> {
        let flag = self.flag.load(Ordering::Relaxed);
        if flag != 1 && flag != 2 {
            return None;
        }
        let pid = task::current_pid();
        for slot in &self.pids {
            match slot.load(Ordering::Relaxed) {
                0 => return None,
                p if p == pid => return Some(flag),
                _ => {}
            }
        }
        None
    }
}

/// The source of the scene hint.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
static SCENE_HINT: ctx::HintSource = ctx::HintSource::new(ctx::Hint::Scene);

/// The TIDs that got the hint from the last mirror; used under `WRITE_LOCK` only.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
static HINTED: [AtomicI32; PIDS] = [const { AtomicI32::new(0) }; PIDS];

#[cfg(CONFIG_LUNAR_CORE_CTX)]
fn hint(tid: i32, on: bool) {
    if let Some(task) = task::Task::by_vpid(tid) {
        SCENE_HINT.set(&task, on);
    }
}

/// Mirrors the list that `hit()` matches into the scene hint; with `WRITE_LOCK` held.
///
/// Sets the hint on the new list first and then clears it on the threads of the last mirror
/// that are no longer listed, so that a thread on both lists never loses it in between.
#[cfg(CONFIG_LUNAR_CORE_CTX)]
fn sync_hints(scene: &Scene) {
    let mut list = [0; PIDS];
    let flag = scene.flag.load(Ordering::Relaxed);
    if flag == 1 || flag == 2 {
        for (tid, slot) in list.iter_mut().zip(&scene.pids) {
            match slot.load(Ordering::Relaxed) {
                0 => break,
                pid => *tid = pid,
            }
        }
    }
    for &tid in list.iter().take_while(|&&tid| tid != 0) {
        hint(tid, true);
    }
    for old in &HINTED {
        let tid = old.load(Ordering::Relaxed);
        if tid != 0 && !list.contains(&tid) {
            hint(tid, false);
        }
    }
    for (old, tid) in HINTED.iter().zip(list) {
        old.store(tid, Ordering::Relaxed);
    }
}

/// The new watermark: a quarter (flag 1) or an eighth (flag 2) less for a task on the list, an
/// eighth more for everyone else. Wrapping like the stock module.
fn boosted_mark(mark: c_ulong, hit: Option<i32>) -> c_ulong {
    match hit {
        Some(flag) => mark.wrapping_sub(mark >> if flag == 1 { 2 } else { 3 }),
        None => mark.wrapping_add(mark >> 3),
    }
}

lunar::vendor_hook! {
    /// `android_vh_get_page_wmark(unsigned int alloc_flags, unsigned long *page_wmark)`.
    struct GetPageWmark: android_vh_get_page_wmark(
        scene: &Scene,
        _alloc_flags,
        mark,
    ) => on_get_page_wmark;
}

fn on_get_page_wmark(
    scene: &Scene,
    _alloc_flags: lunar::ffi::c_uint,
    mark: &mut lunar::ffi::c_ulong,
) {
    let hit = scene.hit();
    *mark = boosted_mark(*mark, hit);
}

lunar::vendor_hook! {
    /// `android_vh_shrink_slab_bypass(gfp_t gfp_mask, int nid, struct mem_cgroup *memcg,
    /// int priority, bool *bypass)`.
    struct ShrinkSlabBypass: android_vh_shrink_slab_bypass as um_shrink_slab_bypass(
        scene: &Scene,
        _gfp,
        _nid,
        _memcg,
        _priority,
        bypass,
    ) => on_shrink_slab_bypass;
}

fn on_shrink_slab_bypass(
    scene: &Scene,
    _gfp: lunar::bindings::gfp_t,
    _nid: lunar::ffi::c_int,
    _memcg: Option<&lunar::cgroup::MemCgroup>,
    _priority: lunar::ffi::c_int,
    bypass: &mut bool,
) {
    if scene.hit().is_some() {
        *bypass = true;
    }
}

impl ProcFile for Scene {
    const WRITE_MAX: usize = 126;

    fn show(&self, seq: &procfs::SeqFile) -> Result {
        // Snapshot all six slots before printing, as um_scene_load did for the C show callback.
        let flag = self.flag.load(Ordering::Relaxed);
        let mut pids = [0; PIDS];
        for (pid, slot) in pids.iter_mut().zip(&self.pids) {
            *pid = slot.load(Ordering::Relaxed);
        }
        procfs::seq_print!(seq, "BOOST_SCENE: {}\n", flag);
        procfs::seq_print!(seq, "{} PID Array:\n", PIDS);
        for pid in pids {
            if pid == 0 {
                break;
            }
            procfs::seq_print!(seq, "{} ", pid);
        }
        procfs::seq_print!(seq, "\n");
        Ok(())
    }

    fn write_data(&self, data: WriteData<'_>) -> Result<usize> {
        let input = data.data_cstr();
        let mut flag: c_int = 0;
        if parse::sscanf_i32(input, &mut flag) != 1 {
            return Err(EINVAL);
        }
        let _guard = WRITE_LOCK.lock()?;
        self.flag.store(flag, Ordering::Relaxed);
        let sf = self.sf_pid.load(Ordering::Relaxed);
        if sf != 0 {
            self.pids[0].store(sf, Ordering::Relaxed);
        }
        if flag != 1 && flag != 2 {
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            sync_hints(self);
            return Ok(data.data().len());
        }
        let mut vals: [c_int; PIDS] = [0; PIDS];
        let n = parse::sscanf_i32_six(input, &mut vals);
        for slot in &self.pids {
            slot.store(0, Ordering::Relaxed);
        }
        self.flag.store(vals[0], Ordering::Relaxed);
        // Pack from slot 0: the surfaceflinger PID (if set), then the nonzero written PIDs. The
        // stock module wrote them to slots 1..5 and left slot 0 at 0 (see the module comment).
        let list =
            Iterator::chain(core::iter::once(sf), vals[1..].iter().copied()).filter(|&p| p != 0);
        for (slot, pid) in self.pids.iter().zip(list) {
            slot.store(pid, Ordering::Relaxed);
        }
        if n <= 1 {
            self.flag.store(0, Ordering::Relaxed);
            lunar::pr_raw!(
                err,
                "unfair_mem: set /proc/mi_mem_engine/scene_tid  failed\n"
            );
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            sync_hints(self);
            return Err(ENOSPC);
        }
        #[cfg(CONFIG_LUNAR_CORE_CTX)]
        sync_hints(self);
        Ok(data.data().len())
    }

    fn too_long(&self, _count: usize) -> Error {
        ENOSPC
    }
}

struct SfPid;

static SF_PID: SfPid = SfPid;

impl ProcFile for SfPid {
    const WRITE_MAX: usize = 126;

    fn show(&self, seq: &procfs::SeqFile) -> Result {
        procfs::seq_print!(seq, "surfaceflinger PID :\n");
        procfs::seq_print!(seq, "{} ", SCENE.sf_pid.load(Ordering::Relaxed));
        procfs::seq_print!(seq, "\n");
        Ok(())
    }

    fn write_data(&self, data: WriteData<'_>) -> Result<usize> {
        let mut pid: c_int = 0;
        // Retain the original C parser's trailing whitespace in the format string.
        if parse::sscanf_i32_space(data.data_cstr(), &mut pid) != 1 {
            return Err(EINVAL);
        }
        let _guard = WRITE_LOCK.lock()?;
        SCENE.sf_pid.store(pid, Ordering::Relaxed);
        Ok(data.data().len())
    }

    fn too_long(&self, _count: usize) -> Error {
        ENOSPC
    }
}

/// Failures only log: retain a successfully created directory and either successful file.
fn proc_init() -> Option<Dir> {
    let mut dir = match Dir::new(c_str!("mi_mem_engine")) {
        Ok(dir) => dir,
        Err(_) => {
            lunar::pr_raw!(err, "unfair_mem: create /proc/mi_mem_engine failed\n");
            return None;
        }
    };
    if dir.add_file(c_str!("scene_tid"), 0o664, &SCENE).is_err() {
        lunar::pr_raw!(
            err,
            "unfair_mem: create /proc/mi_mem_engine/scene_tid failed\n"
        );
    }
    if dir.add_file(c_str!("sf_pid"), 0o664, &SF_PID).is_err() {
        lunar::pr_raw!(
            err,
            "unfair_mem: create /proc/mi_mem_engine/sf_pid failed\n"
        );
    }
    Some(dir)
}

/// The proc files are removed after the hooks (field drop order follows `Drop::drop`); the
/// hint claim is the last field, so it clears the hint once no writer can set it any more.
struct Unfairmem {
    _wmark: Option<Registration<GetPageWmark>>,
    _slab: Option<Registration<ShrinkSlabBypass>>,
    proc: Option<Dir>,
    #[cfg(CONFIG_LUNAR_CORE_CTX)]
    _hint: Option<ctx::HintClaim>,
}

impl kernel::Module for Unfairmem {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        WRITE_LOCK.init(c_str!("um_write_lock"))?;
        pr_err!("in unfair_mem_init\n");
        // Like the stock module, a hook that fails to register is ignored (the stock module does
        // not even log it).
        let wmark = Registration::<GetPageWmark>::new_static(&SCENE)
            .inspect_err(|e| pr_err!("register get_page_wmark failed: {}\n", e.to_errno()))
            .ok();
        let slab = Registration::<ShrinkSlabBypass>::new_static(&SCENE)
            .inspect_err(|e| pr_err!("register shrink_slab_bypass failed: {}\n", e.to_errno()))
            .ok();
        SCENE.flag.store(0, Ordering::Relaxed);
        // Without the claim, the list still works and the hint stays off.
        #[cfg(CONFIG_LUNAR_CORE_CTX)]
        let hint = SCENE_HINT
            .claim()
            .inspect_err(|e| pr_err!("claim the scene hint failed: {}\n", e.to_errno()))
            .ok();
        let proc = proc_init();
        Ok(Unfairmem {
            _wmark: wmark,
            _slab: slab,
            proc,
            #[cfg(CONFIG_LUNAR_CORE_CTX)]
            _hint: hint,
        })
    }
}

impl Drop for Unfairmem {
    fn drop(&mut self) {
        self._wmark.take();
        self._slab.take();
        drop(self.proc.take());
        pr_err!("in unfair_mem_exit\n");
    }
}

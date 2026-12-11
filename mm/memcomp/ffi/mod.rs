// SPDX-License-Identifier: GPL-2.0-only

//! The kernel side of memcomp: the entry points of `<lunar/memcomp.h>` that the zram host
//! calls, the engine of zram0, its environment (`engine.rs`), its leaf memory
//! (`engine/table.rs`) and the memory cgroup offline hook.
//!
//! The engine lives from `lunar_memcomp_init()` to `lunar_memcomp_reset()`. The host calls the
//! other entry points only in between, for the device it set up, and resets only a device that
//! nobody has open and that has no I/O in flight; so those entry points use the engine without a
//! lock. The setup lock orders setup, the attach of a backing device and reset against the node
//! reads. The offline hook runs with preemption off and cannot take that lock: it is an RCU
//! reader, and reset waits for a grace period after it unpublishes the engine and before it
//! frees it.
//!
//! The writeback and readback entry points come from the zram OEM layer at any time and sleep:
//! each enters the engine's gate inside an RCU read section and holds it for the whole call.
//! Reset unpublishes the engine, waits for a grace period (after which every such call either
//! holds the gate or finds no engine), stops the gate, waits until it is idle (every call and
//! every write in flight has left it), takes every slot out while the backing device is still
//! attached, then drops the backing device and frees the engine.

#![allow(unsafe_code)]

use core::ptr::{
    null_mut,
    NonNull, //
};
use core::sync::atomic::{
    AtomicBool,
    AtomicPtr,
    AtomicUsize,
    Ordering::{
        Acquire,
        Release, //
    }, //
};

use lunar::bindings::{
    cgroup_subsys_state,
    mem_cgroup,
    PF_KSWAPD,
    PF_MEMALLOC, //
};
use lunar::module::Forever;
use lunar::prelude::*;
use lunar::sync::{
    rcu,
    StaticMutex, //
};
use lunar::task::CurrentExt;
use lunar::vendor_hook::Permanent;

use crate::engine::writeback::Wrote;
use crate::engine::{
    Engine,
    Error as EngineError,
    Source, //
};
use engine::table::KernelLeaves;
use engine::{
    page_memcg,
    Kernel,
    Memcg,
    Page, //
};
use generated::{
    lunar_memcomp_owner_stat as OwnerStats,
    lunar_memcomp_stat as Stats,
    memcomp_in_reclaim,
    page,
    synchronize_rcu,
    zram, //
};

#[cfg(CONFIG_LUNAR_MM_MEMCOMP_DEBUG)]
pub(crate) mod debug;
#[cfg(CONFIG_LUNAR_MM_MEMCOMP_DIRECT)]
pub(crate) mod direct;
mod engine;

mod generated {
    #![expect(
        dead_code,
        unreachable_pub,
        reason = "bindgen output declares more than memcomp uses"
    )]

    pub(crate) use lunar::bindings::*;

    /// Opaque C `struct zram`, the host's device.
    #[repr(C)]
    pub(crate) struct zram {
        _opaque: [u8; 0],
    }

    /// Opaque C `struct zcomp_strm`, a compression stream of the host.
    #[repr(C)]
    pub(crate) struct zcomp_strm {
        _opaque: [u8; 0],
    }

    /// Opaque C `struct page`, only behind pointers (its layout depends on the configuration).
    #[repr(C)]
    pub(crate) struct page {
        _opaque: [u8; 0],
    }

    /// Opaque C `struct mem_cgroup`, only behind pointers.
    #[repr(C)]
    pub(crate) struct mem_cgroup {
        _opaque: [u8; 0],
    }

    /// Opaque C `struct folio`, only behind pointers (the direct swap paths).
    #[repr(C)]
    pub(crate) struct folio {
        _opaque: [u8; 0],
    }

    /// Opaque C `struct block_device`, only behind pointers (the direct swap paths).
    #[repr(C)]
    pub(crate) struct block_device {
        _opaque: [u8; 0],
    }

    include!("ffi_bindings.rs");
}

/// The page size the engine supports.
pub(crate) const PAGE: usize = 4096;

// The zram OEM layer, which cannot generate this type, keeps a copy of struct
// lunar_memcomp_owner_stat with these size and offsets: a change of the header must change it.
const _: () = {
    use core::mem::{
        align_of,
        offset_of,
        size_of, //
    };
    assert!(size_of::<OwnerStats>() == 72);
    assert!(align_of::<OwnerStats>() == 8);
    assert!(offset_of!(OwnerStats, comp_pages) == 0);
    assert!(offset_of!(OwnerStats, comp_size) == 8);
    assert!(offset_of!(OwnerStats, comp_fault) == 16);
    assert!(offset_of!(OwnerStats, comp_drop) == 24);
    assert!(offset_of!(OwnerStats, wb_exts) == 32);
    assert!(offset_of!(OwnerStats, wb_pages) == 40);
    assert!(offset_of!(OwnerStats, wb_size) == 48);
    assert!(offset_of!(OwnerStats, wb_fault) == 56);
    assert!(offset_of!(OwnerStats, wb_drop) == 64);
};

/// The engine of zram0.
pub(crate) type Zram0 = Engine<Kernel>;

/// The offline hook, attached for good.
pub(crate) type OfflineHook = mem_cgroup_css_offline::Hook;

/// The data of the offline hook; the hook needs none.
pub(crate) struct Offline;

/// Owns the engine between setup and reset.
static SETUP: StaticMutex<Option<KBox<Zram0>>> = StaticMutex::new(None);

/// The engine that `SETUP` owns, for the entry points that the host calls while it exists.
static ENGINE: AtomicPtr<Zram0> = AtomicPtr::new(null_mut());

/// Set once module init has done every step; until then no engine is set up.
static READY: AtomicBool = AtomicBool::new(false);

/// The data that the offline hook gets.
static OFFLINE: Offline = Offline;

/// The address that a reset waiting for the gate sleeps on; its value is unused.
#[cfg_attr(
    not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK),
    expect(dead_code, reason = "without writeback nothing enters the gate")
)]
static DRAIN: AtomicUsize = AtomicUsize::new(0);

/// Sets up the setup lock; module init, before the host can call in.
pub(crate) fn init() -> Result {
    SETUP.init(c"memcomp_setup")?;
    engine::table::init()
}

/// Module init is complete: the nodes exist and the offline hook is attached.
pub(crate) fn ready() {
    READY.store(true, Release);
}

/// Calls `f` with the engine, if there is one, under the setup lock. Process context.
pub(crate) fn with_engine<R>(f: impl FnOnce(&Zram0) -> R) -> Option<R> {
    let setup = SETUP.lock().ok()?;
    setup.as_deref().map(f)
}

/// The engine of `zram`, for an entry point that the host calls between setup and reset.
fn engine(zram: *mut zram) -> Option<&'static Zram0> {
    published().filter(|engine| engine.env().is(zram))
}

/// The published engine, for an entry point of the host, an RCU reader or a direct swap hook.
fn published() -> Option<&'static Zram0> {
    let engine = ENGINE.load(Acquire);
    // SAFETY: a published engine stays until reset, which the host runs only when no entry
    // point can run and nobody has the device open, and which waits for a grace period after it
    // unpublishes the engine (module documentation). A direct swap hook finds the engine inside
    // an RCU read section and then keeps it only while the swap core holds zram0 open
    // (ffi/direct.rs).
    unsafe { engine.as_ref() }
}

fn build(zram: NonNull<zram>, disksize: u64) -> Result<KBox<Zram0>> {
    let pages = usize::try_from(disksize / PAGE as u64).map_err(|_| EINVAL)?;
    let env = Kernel::new(zram)?;
    let slots = KernelLeaves::new(pages)?;
    let owners = KernelLeaves::new(1 << 16)?;
    let engine = Engine::new(env, slots, owners).map_err(|_| ENOMEM)?;
    Ok(KBox::new(engine, GFP_KERNEL)?)
}

/// Where the current store comes from.
///
/// Direct reclaim, of the page allocator or of a memory cgroup, runs with `PF_MEMALLOC` and a
/// reclaim state; `MADV_PAGEOUT` has `PF_MEMALLOC` but no reclaim state, so it counts as other.
fn source() -> Source {
    let flags = current().flags();
    if flags & PF_KSWAPD != 0 {
        Source::Kswapd
    // SAFETY: reads a field of the current task.
    } else if flags & PF_MEMALLOC != 0 && unsafe { memcomp_in_reclaim() } {
        Source::Direct
    } else {
        Source::Other
    }
}

fn errno(error: EngineError) -> c_int {
    let error = match error {
        EngineError::NoMem => ENOMEM,
        EngineError::Compress | EngineError::Range => EINVAL,
        EngineError::Io => EIO,
    };
    error.to_errno()
}

#[no_mangle]
extern "C" fn lunar_memcomp_init(zram: *mut zram, device: c_int, disksize: u64) -> bool {
    if device != 0 || lunar::mm::PAGE_SIZE != PAGE || !READY.load(Acquire) {
        return false;
    }
    // A size below one page (the host's page alignment may wrap to 0) gets no engine: the host
    // table refuses it, as on a device without memcomp.
    if disksize < PAGE as u64 {
        return false;
    }
    let Some(zram) = NonNull::new(zram) else {
        return false;
    };
    let Ok(mut setup) = SETUP.lock() else {
        return false;
    };
    if setup.is_some() {
        return false;
    }
    match build(zram, disksize) {
        Ok(engine) => {
            engine.env().serve(&engine);
            let published = core::ptr::from_ref::<Zram0>(&*engine).cast_mut();
            *setup = Some(engine);
            ENGINE.store(published, Release);
            engine::table::fill_spares();
            true
        }
        Err(error) => {
            pr_warn!("no engine for zram0: {:?}\n", error);
            // A table that was made may have asked for spare leaves.
            engine::table::free_spares();
            false
        }
    }
}

#[no_mangle]
extern "C" fn lunar_memcomp_reset(zram: *mut zram) {
    let engine = {
        let Ok(mut setup) = SETUP.lock() else {
            return;
        };
        if !setup.as_ref().is_some_and(|engine| engine.env().is(zram)) {
            return;
        }
        ENGINE.store(null_mut(), Release);
        setup.take()
    };
    let Some(engine) = engine else {
        return;
    };
    // SAFETY: process context; waits for the offline hooks and for the writeback and readback
    // calls that may have found the engine before it was unpublished.
    unsafe { synchronize_rcu() };
    if !engine.gate().stop() {
        wait_idle(&engine);
    }
    // The extents are still there for the slots on the backing device.
    engine.clear();
    engine.env().detach();
    drop(engine);
    // No engine is left to take a spare leaf or to ask for one.
    engine::table::free_spares();
}

/// Sleeps until the stopped gate is idle, warning every 30 s. Process context.
#[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
fn wait_idle(engine: &Zram0) {
    let idle = || engine.gate().idle();
    while !lunar::sync::wait_var_timeout(&DRAIN, lunar::time::msecs_to_jiffies(30_000), idle) {
        pr_warn!("reset waits for backing-device I/O of zram0\n");
    }
}

/// Without writeback nothing enters the gate; polls in case something does.
#[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
fn wait_idle(engine: &Zram0) {
    while !engine.gate().idle() {
        lunar::time::delay::fsleep(lunar::time::Delta::from_millis(1));
    }
}

/// The gate went idle after a stop: wakes the reset that waits for it.
pub(crate) fn drained() {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    lunar::sync::wake_up_var(&DRAIN);
}

/// Waits `pack_delay_ms` of the debug build, after an extent is packed and before it is sent.
pub(crate) fn pack_delay() {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_DEBUG)]
    crate::debug::pack_delay();
}

/// Waits `done_delay_ms` of the debug build, at the start of the end of a write.
#[cfg_attr(
    not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK),
    expect(dead_code, reason = "only writes wait here")
)]
pub(crate) fn done_delay() {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_DEBUG)]
    crate::debug::done_delay();
}

/// The published engine with the gate entered, for a call that may sleep: one RCU read section
/// covers the lookup and the entry, so reset either waits for this call or it finds no engine.
/// The caller exits the gate.
#[cfg_attr(
    not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK),
    expect(
        dead_code,
        reason = "only writeback and readback sleep inside the gate"
    )
)]
fn entered() -> Option<&'static Zram0> {
    let _rcu = rcu::read_lock();
    let engine = published()?;
    engine.gate().enter().then_some(engine)
}

#[no_mangle]
extern "C" fn lunar_memcomp_attach_disk(zram: *mut zram, disk: *const c_void) -> bool {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    {
        let disk = disk.cast::<lunar::block::extent::Disk>();
        if disk.is_null() {
            return false;
        }
        let Ok(setup) = SETUP.lock() else {
            return false;
        };
        let Some(engine) = setup.as_deref().filter(|engine| engine.env().is(zram)) else {
            return false;
        };
        // SAFETY: the caller passes a reference that Arc::into_raw() made and keeps it for the
        // call (<lunar/memcomp.h>); the engine takes its own.
        let disk = unsafe { lunar::sync::ArcBorrow::from_raw(disk) }.into();
        match engine.env().attach(disk) {
            Ok(extents) => {
                pr_info!("zram0 writes back to a disk of {} extents\n", extents);
                true
            }
            Err(error) => {
                pr_warn!("no writeback for zram0: {:?}\n", error);
                false
            }
        }
    }
    #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
    {
        let _ = (zram, disk);
        false
    }
}

#[no_mangle]
extern "C" fn lunar_memcomp_writeback(
    memcg: *mut generated::mem_cgroup,
    bytes: u64,
    sync: bool,
    stop: *mut c_ulong,
    stop_bit: c_uint,
    io: *mut u64,
) -> c_long {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    let wrote = entered().map_or(Wrote::default(), |engine| {
        // SAFETY: the caller keeps the cgroup for the call (<lunar/memcomp.h>).
        let memcg = NonNull::new(memcg).map(|memcg| unsafe { Memcg::new(memcg) });
        let stopped = || stop_asked(stop, stop_bit);
        let wrote = engine.writeback(memcg.as_ref(), bytes, sync, stopped);
        engine.exit();
        wrote
    });
    #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
    let wrote = {
        let _ = (memcg, bytes, sync, stop, stop_bit);
        Wrote::default()
    };
    if let Some(io) = NonNull::new(io) {
        // SAFETY: the caller passes its own number for the call.
        unsafe { io.as_ptr().write(wrote.io) };
    }
    c_long::try_from(wrote.bytes).unwrap_or(c_long::MAX)
}

#[no_mangle]
extern "C" fn lunar_memcomp_readback(memcg: *mut generated::mem_cgroup, bytes: u64) -> c_long {
    #[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
    let read = entered().map_or(0, |engine| {
        // SAFETY: the caller keeps the cgroup for the call (<lunar/memcomp.h>).
        let memcg = NonNull::new(memcg).map(|memcg| unsafe { Memcg::new(memcg) });
        let read = engine.readback(memcg.as_ref(), bytes);
        engine.exit();
        read
    });
    #[cfg(not(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK))]
    let read = {
        let _ = (memcg, bytes);
        0u64
    };
    c_long::try_from(read).unwrap_or(c_long::MAX)
}

/// Whether bit `bit` of the caller's word `stop` is set; clears it if so.
#[cfg(CONFIG_LUNAR_MM_MEMCOMP_WRITEBACK)]
fn stop_asked(stop: *mut c_ulong, bit: c_uint) -> bool {
    if stop.is_null() || bit >= usize::BITS {
        return false;
    }
    use core::sync::atomic::Ordering::SeqCst;

    let mask = 1usize << bit;
    // SAFETY: the caller passes an aligned word that it changes only atomically, and keeps it
    // for the call (<lunar/memcomp.h>); c_ulong and usize have one layout.
    let word = unsafe { AtomicUsize::from_ptr(stop.cast::<usize>()) };
    word.fetch_and(!mask, SeqCst) & mask != 0
}

#[no_mangle]
extern "C" fn lunar_memcomp_write(zram: *mut zram, index: u32, page: *mut page) -> c_int {
    let (Some(engine), Some(page)) = (engine(zram), NonNull::new(page)) else {
        return ENODEV.to_errno();
    };
    // SAFETY: the host passes a page that it keeps for the call.
    let page = unsafe { Page::from_raw(page) };
    let memcg = page_memcg(page);
    match engine.store(index as usize, page, memcg.as_ref(), source()) {
        Ok(()) => 0,
        Err(error) => errno(error),
    }
}

#[no_mangle]
extern "C" fn lunar_memcomp_read(zram: *mut zram, index: u32, page: *mut page) -> c_int {
    let (Some(engine), Some(page)) = (engine(zram), NonNull::new(page)) else {
        return ENODEV.to_errno();
    };
    // SAFETY: as in lunar_memcomp_write.
    let page = unsafe { Page::from_raw(page) };
    match engine.load(index as usize, page) {
        Ok(()) => 0,
        Err(error) => errno(error),
    }
}

#[no_mangle]
extern "C" fn lunar_memcomp_free(zram: *mut zram, index: u32) {
    if let Some(engine) = engine(zram) {
        engine.free(index as usize);
    }
}

#[no_mangle]
extern "C" fn lunar_memcomp_stat(zram: *mut zram, stat: *mut Stats) {
    let (Some(engine), Some(stat)) = (engine(zram), NonNull::new(stat)) else {
        return;
    };
    let snap = engine.snapshot();
    let value = Stats {
        pages: snap.pages,
        compressed: snap.compressed,
        same_pages: snap.samefill_pages,
        huge_pages: snap.raw_pages,
        huge_pages_since: snap.raw_store,
        writestall: snap.zs_retry,
    };
    // SAFETY: the host passes its own structure for the call; it may be uninitialised, so it is
    // written whole and never referenced.
    unsafe { stat.as_ptr().write(value) };
}

#[no_mangle]
extern "C" fn lunar_memcomp_owner_stat(
    memcg: *mut generated::mem_cgroup,
    stat: *mut OwnerStats,
) -> bool {
    let Some(stat) = NonNull::new(stat) else {
        return false;
    };
    // Reset unpublishes the engine and waits for a grace period before it frees it (module
    // documentation).
    let _rcu = rcu::read_lock();
    let Some(engine) = published() else {
        return false;
    };
    let numbers = match NonNull::new(memcg) {
        // SAFETY: the caller keeps the cgroup for the call (<lunar/memcomp.h>).
        Some(memcg) => engine.owner_stat(Some(&unsafe { Memcg::new(memcg) })),
        None => engine.totals(),
    };
    let value = OwnerStats {
        comp_pages: numbers.comp_pages,
        comp_size: numbers.comp_size,
        comp_fault: numbers.comp_fault,
        comp_drop: numbers.comp_drop,
        wb_exts: numbers.wb_exts,
        wb_pages: numbers.wb_pages,
        wb_size: numbers.wb_size,
        wb_fault: numbers.wb_fault,
        wb_drop: numbers.wb_drop,
    };
    // SAFETY: the caller passes its own structure for the call; it may be uninitialised, so it
    // is written whole and never referenced.
    unsafe { stat.as_ptr().write(value) };
    true
}

/// Attaches the offline hook for good.
pub(crate) fn attach(forever: Forever) -> Result<Permanent<OfflineHook>> {
    mem_cgroup_css_offline::register_permanent(&OFFLINE, forever)
}

/// A memory cgroup goes offline: its owner, if the engine has one for it, becomes an orphan.
#[lunar::hook(android_vh_mem_cgroup_css_offline, permanent)]
pub(crate) fn mem_cgroup_css_offline(
    _data: &Offline,
    _css: *mut cgroup_subsys_state,
    memcg: *mut mem_cgroup,
) {
    let Some(memcg) = NonNull::new(memcg.cast::<generated::mem_cgroup>()) else {
        return;
    };
    // The probe runs with preemption off, so it is an RCU reader (module documentation).
    let Some(engine) = published() else {
        return;
    };
    // SAFETY: the cgroup core holds the cgroup for the offline callback.
    let memcg = unsafe { Memcg::new(memcg) };
    engine.offline(&memcg);
}

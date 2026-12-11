// SPDX-License-Identifier: GPL-2.0

//! Runtime coverage of memcg and cpu controller files, the reclaim hooks of the zram OEM layer,
//! eventfd and the file LRU walk; qemu/memcg.sh drives its files.

use core::sync::atomic::{
    AtomicI64,
    AtomicU64,
    Ordering, //
};

use lunar::block::BlockDevice;
use lunar::cgroup::files::{
    seq_print,
    seq_write,
    SeqFile, //
};
use lunar::cgroup::{
    Charge,
    Css,
    MemCgroup,
    PageState, //
};
use lunar::eventfd::{
    Eventfd,
    EventfdSlot, //
};
use lunar::lru::{
    LockedFolio,
    Lruvec, //
};
use lunar::mm::{
    AddressSpace,
    BorrowedPage,
    Folio,
    PgData,
    Scan,
    ScanBalance, //
};
use lunar::prelude::*;
use lunar::str::CStr;
use lunar::vendor_hook::Registration;

use ffi::{
    mem_cgroup_alloc,
    mem_cgroup_css_online,
    mem_cgroup_free, //
};

mod ffi;

lunar::module! {
    type: Memcg,
    name: "lunar_memcg",
    description: "memcg files, reclaim hooks, eventfd and LRU walk coverage",
}

/// What the last walk saw.
struct WalkTotals {
    scanned: AtomicU64,
    isolated: AtomicU64,
    locked: AtomicU64,
    moved: AtomicU64,
}

/// Calls of each hook since load.
struct Counts {
    alloc: AtomicU64,
    free: AtomicU64,
    online: AtomicU64,
    charge: AtomicU64,
    add_folio: AtomicU64,
    shrink_node: AtomicU64,
    shrink_memcgs: AtomicU64,
    bypass: AtomicU64,
    scan_type: AtomicU64,
    swappiness: AtomicU64,
    /// Calls of the default-priority tune_swappiness probe.
    first: AtomicU64,
    /// Calls of the late probe that came before the default-priority one.
    misordered: AtomicU64,
}

static VALUE: AtomicU64 = AtomicU64::new(0);
static SIGNED: AtomicI64 = AtomicI64::new(0);
static NOTE: AtomicU64 = AtomicU64::new(0);
static EVENT: EventfdSlot = EventfdSlot::new();

static WALK: WalkTotals = WalkTotals {
    scanned: AtomicU64::new(0),
    isolated: AtomicU64::new(0),
    locked: AtomicU64::new(0),
    moved: AtomicU64::new(0),
};

static COUNTS: Counts = Counts {
    alloc: AtomicU64::new(0),
    free: AtomicU64::new(0),
    online: AtomicU64::new(0),
    charge: AtomicU64::new(0),
    add_folio: AtomicU64::new(0),
    shrink_node: AtomicU64::new(0),
    shrink_memcgs: AtomicU64::new(0),
    bypass: AtomicU64::new(0),
    scan_type: AtomicU64::new(0),
    swappiness: AtomicU64::new(0),
    first: AtomicU64::new(0),
    misordered: AtomicU64::new(0),
};

lunar::cgroup! {
    FILES {
        controller: memory,
        prefix: lunar_memcg,
        value {
            read_u64: value_read,
            write_u64: value_write,
        },
        signed {
            read_s64: signed_read,
            write_s64: signed_write,
        },
        note {
            show: note_show,
            write: note_write,
        },
        denied {
            read_u64: denied_read,
        },
        denied_signed {
            read_s64: denied_signed_read,
        },
        root {
            root_only: true,
            read_u64: value_read,
        },
        child {
            not_on_root: true,
            read_u64: value_read,
        },
        #[cfg(not(CONFIG_MEMCG))]
        absent {
            read_u64: value_read,
        },
        event {
            write: event_write,
        },
        walk {
            show: walk_show,
            write: walk_write,
        },
        hooks {
            root_only: true,
            show: hooks_show,
        },
        state {
            show: state_show,
        },
    },
}

lunar::cgroup! {
    CPU_FILES {
        controller: cpu,
        prefix: lunar_memcg,
        id {
            read_s64: id_read,
            write_s64: id_write,
        },
        name {
            not_on_root: true,
            show: name_show,
            write: name_write,
        },
    },
}

fn value_read(_memcg: &MemCgroup) -> Result<u64> {
    Ok(VALUE.load(Ordering::Relaxed))
}

fn value_write(_memcg: &MemCgroup, value: u64) -> Result {
    VALUE.store(value, Ordering::Relaxed);
    Ok(())
}

fn signed_read(_memcg: &MemCgroup) -> Result<i64> {
    Ok(SIGNED.load(Ordering::Relaxed))
}

fn signed_write(_memcg: &MemCgroup, value: i64) -> Result {
    SIGNED.store(value, Ordering::Relaxed);
    Ok(())
}

fn note_show(_memcg: &MemCgroup, m: &SeqFile) -> Result {
    seq_print!(m, "note {}\n", NOTE.load(Ordering::Relaxed));
    Ok(())
}

/// Takes a decimal number with optional surrounding white space, as C `kstrtou64(strstrip())`.
fn number(input: &CStr) -> Result<u64> {
    let text = input.to_str().map_err(|_| EINVAL)?.trim();
    text.parse().map_err(|_| EINVAL)
}

fn note_write(_memcg: &MemCgroup, input: &CStr) -> Result {
    NOTE.store(number(input)?, Ordering::Relaxed);
    Ok(())
}

fn denied_read(_memcg: &MemCgroup) -> Result<u64> {
    Err(EPERM)
}

fn denied_signed_read(_memcg: &MemCgroup) -> Result<i64> {
    Err(EPERM)
}

/// Takes the writer's eventfd descriptor, signals it once and keeps it until the next write.
fn event_write(_memcg: &MemCgroup, input: &CStr) -> Result {
    let fd = i32::try_from(number(input)?).map_err(|_| EINVAL)?;
    let event = Eventfd::get(fd)?;
    event.signal();
    drop(EVENT.replace(Some(event)));
    if !EVENT.signal() {
        return Err(EINVAL);
    }
    Ok(())
}

fn walk_show(_memcg: &MemCgroup, m: &SeqFile) -> Result {
    seq_print!(
        m,
        "walk scanned={} isolated={} locked={} moved={}\n",
        WALK.scanned.load(Ordering::Relaxed),
        WALK.isolated.load(Ordering::Relaxed),
        WALK.locked.load(Ordering::Relaxed),
        WALK.moved.load(Ordering::Relaxed)
    );
    Ok(())
}

/// Walks the file LRU of this memcg on every node, at most the written number of pages each;
/// on 6.12 moves the charge of what it locks to the root memcg (the smart cache's move).
fn walk_write(memcg: &MemCgroup, input: &CStr) -> Result {
    let max = usize::try_from(number(input)?).map_err(|_| EINVAL)?;
    with_mover(memcg, |move_to_root| {
        let (mut scanned, mut isolated, mut locked, mut moved) = (0, 0, 0, 0);
        for node in lunar::mm::memory_nodes() {
            let lruvec = Lruvec::of(memcg, node);
            let _ = (
                lruvec.file_pages(),
                lruvec.is_lru_gen(),
                node.id(),
                node.file_pages(),
            );
            let mut walk = lruvec.walk_file(max);
            while let Some(batch) = walk.isolate() {
                for folio in batch {
                    isolated += 1;
                    if let Some(held) = folio.try_lock() {
                        locked += 1;
                        if move_to_root(&held) {
                            moved += held.nr_pages() as u64;
                        }
                    }
                }
            }
            scanned += walk.stats().scanned as u64;
        }
        WALK.scanned.store(scanned, Ordering::Relaxed);
        WALK.isolated.store(isolated, Ordering::Relaxed);
        WALK.locked.store(locked, Ordering::Relaxed);
        WALK.moved.store(moved, Ordering::Relaxed);
    });
    Ok(())
}

lunar::branch! {
    android16_6_12 => {
        /// Runs `f` with a function that moves a locked folio's charge to the root memcg.
        fn with_mover(memcg: &MemCgroup, f: impl FnOnce(&dyn Fn(&LockedFolio<'_>) -> bool)) {
            memcg.move_charges(|mover| f(&|folio| mover.to_root(folio).is_ok()));
        }
    }
    android17_6_18 => {
        fn with_mover(_memcg: &MemCgroup, f: impl FnOnce(&dyn Fn(&LockedFolio<'_>) -> bool)) {
            f(&|_| false);
        }
    }
}

fn hooks_show(_memcg: &MemCgroup, m: &SeqFile) -> Result {
    let c = &COUNTS;
    seq_print!(
        m,
        "hooks alloc={} free={} online={} charge={} add_folio={} shrink_node={} shrink_memcgs={} bypass={} scan_type={} swappiness={} first={} misordered={}\n",
        c.alloc.load(Ordering::Relaxed),
        c.free.load(Ordering::Relaxed),
        c.online.load(Ordering::Relaxed),
        c.charge.load(Ordering::Relaxed),
        c.add_folio.load(Ordering::Relaxed),
        c.shrink_node.load(Ordering::Relaxed),
        c.shrink_memcgs.load(Ordering::Relaxed),
        c.bypass.load(Ordering::Relaxed),
        c.scan_type.load(Ordering::Relaxed),
        c.swappiness.load(Ordering::Relaxed),
        c.first.load(Ordering::Relaxed),
        c.misordered.load(Ordering::Relaxed)
    );
    Ok(())
}

/// The memcg's id, whether it is dying, its page counters, and whether it has an address,
/// written with `seq_write`.
fn state_show(memcg: &MemCgroup, m: &SeqFile) -> Result {
    let anon = memcg.page_state(PageState::ActiveAnon) + memcg.page_state(PageState::InactiveAnon);
    let file = memcg.page_state(PageState::ActiveFile) + memcg.page_state(PageState::InactiveFile);
    seq_print!(
        m,
        "state id={} dying={} anon={} file={} refault={} raw=",
        memcg.id(),
        u8::from(memcg.is_dying()),
        anon,
        file,
        memcg.page_state(PageState::FileRefault)
    );
    let raw = if memcg.as_ptr().is_null() {
        b"0\n"
    } else {
        b"1\n"
    };
    seq_write(m, raw);
    Ok(())
}

/// The css id of the cpu cgroup.
fn id_read(css: &Css) -> Result<i64> {
    Ok(i64::from(css.id()))
}

/// Takes only the css id of the cpu cgroup, so that a write proves which css it reached.
fn id_write(css: &Css, value: i64) -> Result {
    if value != i64::from(css.id()) {
        return Err(EINVAL);
    }
    Ok(())
}

/// The name and css id of the cpu cgroup.
fn name_show(css: &Css, m: &SeqFile) -> Result {
    let mut name = [0; 64];
    seq_write(m, css.name(&mut name).to_bytes());
    seq_print!(m, " {}\n", css.id());
    Ok(())
}

/// Takes only the name of the cpu cgroup, with optional surrounding white space.
fn name_write(css: &Css, input: &CStr) -> Result {
    let mut name = [0; 64];
    let text = input.to_str().map_err(|_| EINVAL)?.trim();
    if text.as_bytes() != css.name(&mut name).to_bytes() {
        return Err(EINVAL);
    }
    Ok(())
}

/// Leaves the charge where it is, after checking that the slot's memcg is online.
#[lunar::hook(android_vh_mem_cgroup_charge)]
fn mem_cgroup_charge(c: &Counts, folio: &Folio, charge: &mut Charge) {
    if folio.nr_pages() == 0 || folio.is_hugetlb() {
        return;
    }
    if let Some(same) = charge.memcg().tryget_online() {
        charge.set(same);
        c.charge.fetch_add(1, Ordering::Relaxed);
    }
}

#[lunar::hook(android_vh_filemap_add_folio)]
fn filemap_add_folio(
    c: &Counts,
    _mapping: &AddressSpace,
    _folio: &Folio,
    _index: lunar::ffi::c_ulong,
) {
    c.add_folio.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_shrink_node)]
fn shrink_node(c: &Counts, _node: &PgData, _target: Option<&MemCgroup>) {
    c.shrink_node.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_shrink_node_memcgs)]
fn shrink_node_memcgs(c: &Counts, _memcg: Option<&MemCgroup>, _skip: &mut bool) {
    c.shrink_memcgs.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_should_memcg_bypass)]
fn should_memcg_bypass(c: &Counts, _memcg: &MemCgroup, _priority: i32, bypass: &mut bool) {
    *bypass = false;
    c.bypass.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_tune_scan_type)]
fn tune_scan_type(c: &Counts, scan: &mut ScanBalance) {
    // Fract cannot replace another value; this keeps whatever C chose.
    let chosen = scan.get();
    scan.set(Scan::Fract);
    if scan.get() == chosen {
        c.scan_type.fetch_add(1, Ordering::Relaxed);
    }
}

/// Runs after the probes at the default priority, though it is attached before
/// `tune_swappiness_first`: every call of this one follows a call of that one, so `first` is
/// always ahead of the calls of this one counted before it. Both count in one sequentially
/// consistent order, which keeps that true across CPUs. Reclaim calls the hook only with swap
/// on, and the QEMU section turns swap on after loading the module, so no call falls between
/// the two attachments.
#[lunar::hook(android_vh_tune_swappiness, late)]
fn tune_swappiness(c: &Counts, _value: &mut i32) {
    let earlier = c.swappiness.fetch_add(1, Ordering::SeqCst);
    if c.first.load(Ordering::SeqCst) <= earlier {
        c.misordered.fetch_add(1, Ordering::Relaxed);
    }
}

#[lunar::hook(android_vh_tune_swappiness, symbol = swappiness_first)]
fn tune_swappiness_first(c: &Counts, _value: &mut i32) {
    c.first.fetch_add(1, Ordering::SeqCst);
}

/// Built, not attached: a restricted hook attaches for good through `module!`.
#[allow(dead_code, reason = "compile coverage of the catalogue entry")]
#[lunar::hook(android_rvh_swap_read_folio_bdev_sync)]
fn swap_read_folio_bdev_sync(
    _c: &Counts,
    bdev: &BlockDevice,
    _sector: u64,
    _page: &BorrowedPage,
    read: &mut bool,
) {
    *read = bdev.dev() == u32::MAX;
}

struct Memcg {
    files: Option<lunar::cgroup::files::Registration>,
    cpu_files: Option<lunar::cgroup::files::Registration>,
    _hooks: (
        Registration<mem_cgroup_alloc::Hook>,
        Registration<mem_cgroup_free::Hook>,
        Registration<mem_cgroup_css_online::Hook>,
        Registration<mem_cgroup_charge::Hook>,
        Registration<filemap_add_folio::Hook>,
        Registration<shrink_node::Hook>,
        Registration<shrink_node_memcgs::Hook>,
        Registration<should_memcg_bypass::Hook>,
        Registration<tune_scan_type::Hook>,
        Registration<tune_swappiness::Hook>,
        Registration<tune_swappiness_first::Hook>,
    ),
}

impl Module for Memcg {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        let files = FILES.register()?;
        if FILES.register().err() != Some(EBUSY) {
            return Err(EINVAL);
        }
        let cpu_files = CPU_FILES.register()?;
        if CPU_FILES.register().err() != Some(EBUSY) {
            return Err(EINVAL);
        }
        // An empty slot has nothing to signal or hand back.
        if EVENT.signal() || EVENT.replace(None).is_some() {
            return Err(EINVAL);
        }
        if MemCgroup::root().is_none() {
            return Err(EINVAL);
        }
        let hooks = (
            mem_cgroup_alloc::register(&COUNTS)?,
            mem_cgroup_free::register(&COUNTS)?,
            mem_cgroup_css_online::register(&COUNTS)?,
            mem_cgroup_charge::register(&COUNTS)?,
            filemap_add_folio::register(&COUNTS)?,
            shrink_node::register(&COUNTS)?,
            shrink_node_memcgs::register(&COUNTS)?,
            should_memcg_bypass::register(&COUNTS)?,
            tune_scan_type::register(&COUNTS)?,
            tune_swappiness::register(&COUNTS)?,
            tune_swappiness_first::register(&COUNTS)?,
        );
        pr_info!("MEMCG load ok\n");
        Ok(Self {
            files: Some(files),
            cpu_files: Some(cpu_files),
            _hooks: hooks,
        })
    }
}

impl Drop for Memcg {
    fn drop(&mut self) {
        // Remove the files first: once their writers are done, nothing refills the slot.
        drop(self.files.take());
        drop(self.cpu_files.take());
        drop(EVENT.replace(None));
    }
}

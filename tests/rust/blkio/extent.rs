// SPDX-License-Identifier: GPL-2.0

//! Extent writeback checks on `/dev/lunar_blkio` (`lunar::block::extent`), and the type of every
//! public item of it, so that the profile builds the whole surface.
//!
//! The device holds two disks of four extents each, one after the other: a Plain one whose two
//! ranges are in reverse order of the device, and a Soft one. Each check prints
//! `BLKIO <check> ok` or `BLKIO <check> FAIL`:
//!
//! - `extent setup`: a second size or cipher, an inline key with serial 0 and a disk without
//!   ranges get `EINVAL`;
//! - `extent map`: the extents, ranges, kind and sectors of the Plain disk;
//! - `extent alloc`: the four extents are handed out once each, a fifth is refused, and a
//!   released one is handed out again;
//! - `extent io`: an `Io` with a ticket of another disk, an extent past the disk or pages past
//!   the extent gets `EINVAL`, and so does a copy past its pages;
//! - `extent plain` and `extent soft`: an extent written asynchronously (`Owner::done` clears
//!   a bit) reads back whole and in part with synchronous reads, decrypted on the Soft disk;
//! - `extent ciphertext`: the Soft extent read through a Plain disk over the same range is not
//!   the plain text;
//! - `extent drain`: the `Io` of a write in flight drops its owner after `Owner::done` and
//!   before it gives its ticket back (the owner's drop waits until the check has seen the
//!   ticket still out); once `Disk::drain` has returned, dropping the disk closes the device,
//!   so it opens exclusively at once; after `Disk::stop`, `Disk::enter` fails;
//! - `extent close`: dropping a disk closes the device at once, so it opens exclusively again.

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicUsize,
    Ordering, //
};

use lunar::{
    block::{
        extent::{
            self,
            Cipher,
            Disk,
            Io,
            Kind,
            Owner,
            Pool,
            Prepared,
            Range,
            Setup,
            Ticket, //
        },
        io::{
            Op,
            Open, //
        }, //
    },
    mm::{
        noio,
        PAGE_SIZE, //
    },
    prelude::*,
    sync::{
        wait_on_bit,
        wait_var_timeout,
        wake_up_bit,
        wake_up_var,
        Arc, //
    },
    time::Jiffies, //
};

use crate::{
    check,
    PATH, //
};

const _: u32 = extent::SHIFT;
const _: usize = extent::SIZE;
const _: usize = extent::PAGES;
const _: u64 = extent::SECTORS;
const _: [Kind; 3] = [Kind::Plain, Kind::Soft, Kind::Inline];
const _: [Cipher; 3] = [Cipher::Plain, Cipher::Soft, Cipher::Inline { key: 1 }];
const _: fn(&'static ThisModule, &CStr, Open) -> Result<Setup> = Setup::open;
const _: fn(&mut Setup, u64) -> Result = Setup::size;
const _: fn(&mut Setup, Cipher) -> Result = Setup::cipher;
const _: fn(Setup, &[Range]) -> Result<Arc<Disk>> = Setup::finish;
const _: fn(&Disk) -> u32 = Disk::extents;
const _: fn(&Disk) -> u64 = Disk::size;
const _: fn(&Disk) -> &[Range] = Disk::targets;
const _: fn(&Disk) -> Kind = Disk::kind;
const _: fn(&Disk) -> u32 = Disk::major;
const _: fn(&Disk) -> u32 = Disk::minor;
const _: fn(&Disk) -> Option<u32> = Disk::alloc;
const _: fn(&Disk, u32) = Disk::release;
const _: fn(&Disk, u32, usize) -> u64 = Disk::sector;
const _: fn(&Disk) -> Option<Ticket> = Disk::enter;
const _: fn(&Disk) = Disk::stop;
const _: fn(&Disk) -> usize = Disk::pending;
const _: fn(&Disk) = |disk| disk.drain(|_| ());
const _: fn() -> Result<Arc<Pool>> = Pool::new;
const _: fn(&Io<Waiter>, Result) = <Waiter as Owner>::end_io;
const _: fn(Arc<Io<Waiter>>, Result) = <Waiter as Owner>::done;

const _: fn(
    &Arc<Disk>,
    Ticket,
    u32,
    usize,
    usize,
    Option<&Arc<Pool>>,
    Waiter,
) -> Result<Arc<Io<Waiter>>> = Io::new;

const _: fn(&Io<Waiter>) -> &Waiter = Io::owner;
const _: fn(&Io<Waiter>) -> &Arc<Disk> = Io::disk;
const _: fn(&Io<Waiter>) -> u32 = Io::eid;
const _: fn(&Io<Waiter>) -> usize = Io::first;
const _: fn(&Io<Waiter>) -> &[lunar::mm::Page] = Io::pages;
const _: fn(&Io<Waiter>, usize, &[u8]) -> Result = Io::write_at;
const _: fn(&Io<Waiter>, usize, &mut [u8]) -> Result = Io::read_at;
const _: fn(&Io<Waiter>, usize) -> Result = Io::zero_from;
const _: for<'a> fn(&'a Arc<Io<Waiter>>, Op) -> Result<Prepared<'a, Waiter>> = Io::prepare;
const _: fn(&Io<Waiter>) -> Result = Io::decrypt;
const _: fn(&Io<Waiter>) -> bool = Io::soft;
const _: fn(Prepared<'_, Waiter>) -> Result = |bio| bio.submit();
const _: fn(Prepared<'_, Waiter>) -> Result = |bio| bio.wait();
const _: fn(&AtomicUsize, Jiffies) -> bool = |var, timeout| wait_var_timeout(var, timeout, || true);
const _: fn(&AtomicUsize) = wake_up_var;
const _: fn() -> Result<KBox<u32>> = || Ok(noio(|| KBox::new(0, GFP_KERNEL))?);
// Bit of Waiter::flags that is set until Owner::done has run.
const BUSY: u32 = 0;
// The extents of each disk.
const EXTENTS: u64 = 4;
// Bits of LINGER, set by the drain check and cleared in this order: the check has dropped its
// reference to the Io (done waits for it), the owner's drop has started (the check waits for
// it), the check has seen the ticket still out (the owner's drop waits for it).
const RELEASED: u32 = 0;
const DROPPING: u32 = 1;
const HELD: u32 = 2;

/// The owner of the checks' I/O: `end_io` and `done` mark that they ran.
pub(crate) struct Waiter {
    ended: AtomicBool,
    flags: AtomicUsize,
    result: AtomicI32,
    // The owner of the drain check, whose done and drop wait for the check (LINGER).
    linger: bool,
    // Set by the done of a lingering owner, which then holds the last reference to the Io.
    armed: AtomicBool,
}

impl Waiter {
    fn new() -> Self {
        Self::with(false)
    }

    fn lingering() -> Self {
        Self::with(true)
    }

    fn with(linger: bool) -> Self {
        Self {
            ended: AtomicBool::new(false),
            flags: AtomicUsize::new(1 << BUSY),
            result: AtomicI32::new(-1),
            linger,
            armed: AtomicBool::new(false),
        }
    }

    // Waits for done; true when the I/O succeeded.
    fn finished(&self) -> bool {
        wait_on_bit(&self.flags, BUSY);
        self.result.load(Ordering::Relaxed) == 0
    }
}

impl Owner for Waiter {
    fn end_io(io: &Io<Self>, _result: Result) {
        io.owner().ended.store(true, Ordering::Release);
    }

    fn done(io: Arc<Io<Self>>, result: Result) {
        let owner = io.owner();
        if owner.linger {
            // Keep the last reference, so that the Io drops here, after the check let it go.
            wait_on_bit(&LINGER, RELEASED);
            owner.armed.store(true, Ordering::Relaxed);
        }
        let errno = match result {
            Ok(()) => 0,
            Err(error) => error.to_errno(),
        };
        owner.result.store(errno, Ordering::Relaxed);
        DONE.fetch_add(1, Ordering::Release);
        owner.flags.fetch_and(!(1 << BUSY), Ordering::Release);
        wake_up_bit(&owner.flags, BUSY);
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if *self.armed.get_mut() {
            // The Io still holds its ticket: wait until the drain check has seen it.
            clear_bit(DROPPING);
            wait_on_bit(&LINGER, HELD);
        }
    }
}

// The number of Owner::done calls so far.
static DONE: AtomicUsize = AtomicUsize::new(0);
// The steps of the drain check (RELEASED, DROPPING, HELD).
static LINGER: AtomicUsize = AtomicUsize::new(0);

/// Runs the extent checks on the device, which no one holds.
pub(crate) fn check_extents(module: &'static ThisModule) -> Result {
    let size = extent::SIZE as u64;
    let len = EXTENTS * size;
    let half = len / 2;

    let mut setup = Setup::open(module, PATH, Open::Exclusive)?;
    let sized = setup.size(len).is_ok() && setup.size(len) == Err(EINVAL);
    let ciphered = setup.cipher(Cipher::Inline { key: 0 }) == Err(EINVAL)
        && setup.cipher(Cipher::Plain).is_ok()
        && setup.cipher(Cipher::Soft) == Err(EINVAL);
    let mut odd = Setup::open(module, PATH, Open::Shared)?;
    let refused = odd.size(len + 512) == Err(EINVAL)
        && odd.size(len).is_ok()
        && odd.finish(&[]).err() == Some(EINVAL);
    check("extent setup", sized && ciphered && refused)?;

    let targets = [
        Range {
            physical: half,
            length: half,
        },
        Range {
            physical: 0,
            length: half,
        },
    ];
    let disk = setup.finish(&targets)?;
    let page_sectors = (PAGE_SIZE / 512) as u64;
    check(
        "extent map",
        disk.extents() == EXTENTS as u32
            && disk.size() == len
            && disk.targets() == targets
            && disk.kind() == Kind::Plain
            && disk.major() == 7
            && disk.sector(0, 0) == half / 512
            && disk.sector(0, 1) == half / 512 + page_sectors
            && disk.sector(2, 0) == 0
            && disk.sector(3, 1) == size / 512 + page_sectors,
    )?;

    let mut taken = [false; EXTENTS as usize];
    let mut once = true;
    for _ in 0..EXTENTS {
        match disk.alloc() {
            Some(eid) if !taken[eid as usize] => taken[eid as usize] = true,
            _ => once = false,
        }
    }
    let full = disk.alloc().is_none();
    disk.release(2);
    let again = disk.alloc() == Some(2);
    for eid in 0..EXTENTS as u32 {
        disk.release(eid);
    }
    check("extent alloc", once && full && again)?;

    check_io(module, &disk, len)?;
    roundtrip(&disk, "extent plain", 2)?;
    drain(module, disk)?;

    let soft = soft_disk(module, len)?;
    roundtrip(&soft, "extent soft", 1)?;
    let mut view = Setup::open(module, PATH, Open::Shared)?;
    view.size(len)?;
    let view = view.finish(&[Range {
        physical: len,
        length: len,
    }])?;
    let raw = read(&view, 1, 0, extent::PAGES)?;
    check("extent ciphertext", raw[..] != pattern(1)?[..])?;
    drop(view);
    drop(soft);

    check(
        "extent close",
        Setup::open(module, PATH, Open::Exclusive).is_ok(),
    )
}

// The Soft disk, over the half of the device after the Plain one.
fn soft_disk(module: &'static ThisModule, len: u64) -> Result<Arc<Disk>> {
    let mut setup = Setup::open(module, PATH, Open::Shared)?;
    setup.size(len)?;
    setup.cipher(Cipher::Soft)?;
    let disk = setup.finish(&[Range {
        physical: len,
        length: len,
    }])?;
    if disk.kind() != Kind::Soft {
        return Err(EINVAL);
    }
    Ok(disk)
}

fn check_io(module: &'static ThisModule, disk: &Arc<Disk>, len: u64) -> Result {
    let mut other = Setup::open(module, PATH, Open::Shared)?;
    other.size(len)?;
    let other = other.finish(&[Range {
        physical: 0,
        length: len,
    }])?;
    let stranger = other.enter().ok_or(EINVAL)?;
    let invalid = |ticket: Ticket, eid, first, nr| {
        Io::new(disk, ticket, eid, first, nr, None, Waiter::new()).err() == Some(EINVAL)
    };
    let refused = invalid(stranger, 0, 0, 1)
        && invalid(disk.enter().ok_or(EINVAL)?, EXTENTS as u32, 0, 1)
        && invalid(disk.enter().ok_or(EINVAL)?, 0, 0, 0)
        && invalid(disk.enter().ok_or(EINVAL)?, 0, 1, extent::PAGES);
    let io = Io::new(
        disk,
        disk.enter().ok_or(EINVAL)?,
        0,
        1,
        1,
        None,
        Waiter::new(),
    )?;
    let mut byte = [0u8; 1];
    let bounded = io.write_at(PAGE_SIZE, &[1]) == Err(EINVAL)
        && io.read_at(PAGE_SIZE, &mut byte) == Err(EINVAL)
        && io.zero_from(PAGE_SIZE + 1) == Err(EINVAL)
        && io.zero_from(PAGE_SIZE).is_ok()
        && io.pages().len() == 1
        && io.first() == 1
        && !io.soft();
    drop(io);
    check(
        "extent io",
        refused && bounded && disk.pending() == 0 && other.pending() == 0,
    )
}

// Byte j of the plain text of extent `eid` in the checks.
fn pattern(eid: u32) -> Result<KVec<u8>> {
    let mut bytes = KVec::with_capacity(extent::SIZE, GFP_KERNEL)?;
    for j in 0..extent::SIZE {
        bytes.push(
            (eid as usize * 29 + j * 11 + j / PAGE_SIZE) as u8,
            GFP_KERNEL,
        )?;
    }
    Ok(bytes)
}

// Reads `nr` pages from page `first` of extent `eid`, decrypted, with a synchronous read.
fn read(disk: &Arc<Disk>, eid: u32, first: usize, nr: usize) -> Result<KVec<u8>> {
    let ticket = disk.enter().ok_or(EINVAL)?;
    let io = Io::new(disk, ticket, eid, first, nr, None, Waiter::new())?;
    io.prepare(Op::Read)?.wait()?;
    io.decrypt()?;
    let mut bytes = KVec::from_elem(0u8, nr * PAGE_SIZE, GFP_KERNEL)?;
    io.read_at(0, &mut bytes)?;
    Ok(bytes)
}

// Writes extent `eid` with the pattern, its last 100 bytes zeroed, and reads it back.
fn roundtrip(disk: &Arc<Disk>, name: &str, eid: u32) -> Result {
    let pool = Pool::new()?;
    let mut text = pattern(eid)?;
    let tail = extent::SIZE - 100;
    let ticket = disk.enter().ok_or(EINVAL)?;
    let io = Io::new(
        disk,
        ticket,
        eid,
        0,
        extent::PAGES,
        Some(&pool),
        Waiter::new(),
    )?;
    io.write_at(0, &text[..tail])?;
    io.zero_from(tail)?;
    for byte in text[tail..].iter_mut() {
        *byte = 0;
    }
    let mut across = [0u8; 20];
    io.read_at(PAGE_SIZE - 10, &mut across)?;
    let copied = across[..] == text[PAGE_SIZE - 10..PAGE_SIZE + 10];
    io.prepare(Op::Write)?.submit()?;
    let written = io.owner().finished() && io.owner().ended.load(Ordering::Acquire);
    drop(io);

    let whole = read(disk, eid, 0, extent::PAGES)?;
    let part = read(disk, eid, 1, 2)?;
    check(
        name,
        copied && written && whole[..] == text[..] && part[..] == text[PAGE_SIZE..3 * PAGE_SIZE],
    )
}

// Clears bit `bit` of LINGER and wakes its waiter.
fn clear_bit(bit: u32) {
    LINGER.fetch_and(!(1 << bit), Ordering::Release);
    wake_up_bit(&LINGER, bit);
}

// Drains the disk, the only holder of the device, while a write is in flight, stops it and
// drops it.
fn drain(module: &'static ThisModule, disk: Arc<Disk>) -> Result {
    // The Ios of the earlier checks may still be dropping on a workqueue: let them go first,
    // so that the ticket counted below is this check's alone.
    disk.drain(|_| ());
    LINGER.store(1 << RELEASED | 1 << DROPPING | 1 << HELD, Ordering::Relaxed);
    let before = DONE.load(Ordering::Acquire);
    let ticket = disk.enter().ok_or(EINVAL)?;
    let io = Io::new(
        &disk,
        ticket,
        3,
        0,
        extent::PAGES,
        None,
        Waiter::lingering(),
    )?;
    io.prepare(Op::Write)?.submit()?;
    drop(io);
    clear_bit(RELEASED);
    // The owner's drop has started, after its done: the Io must still hold its ticket.
    wait_on_bit(&LINGER, DROPPING);
    let held = DONE.load(Ordering::Acquire) == before + 1 && disk.pending() == 1;
    clear_bit(HELD);
    disk.drain(|n| pr_warn!("BLKIO waiting for {} extent I/Os\n", n));
    let drained = disk.pending() == 0;
    disk.stop();
    let stopped = disk.enter().is_none();
    disk.drain(|_| ());
    // No Io holds the disk any more, so this drop closes the device. That the Io drops its
    // disk reference before its ticket is not pinned here: nothing runs between the two.
    drop(disk);
    let closed = Setup::open(module, PATH, Open::Exclusive).is_ok();
    check("extent drain", held && drained && stopped && closed)
}

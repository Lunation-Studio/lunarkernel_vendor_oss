// SPDX-License-Identifier: GPL-2.0

//! Block I/O, inline encryption and keyring sample on the `lunar` crate (android16-6.12).
//!
//! At load time the C half (`keys.c`) adds three test keys to a keyring of its own. Then the
//! module runs these checks and prints `BLKIO <check> ok` for each, or `BLKIO <check> FAIL`:
//!
//! - `keys`: `lunar::crypto::provisioning_key` copies the v2 key, and refuses the v1 key, the
//!   "user" key, the v2 key asked for as a v1 key and a `Secret` too small for it, each with
//!   `key_rejected()` (`EKEYREJECTED`);
//! - `cipher`: `xts(aes)` with that key encrypts a page and decrypts it back, and refuses an IV
//!   of the wrong length;
//! - `bit`: `wait_on_bit` returns at once for a clear bit;
//! - `bulk`: `Page::alloc_into` fills a vector with 40 zeroed pages, over more than one call
//!   of the bulk allocator.
//!
//! When `/dev/lunar_blkio` exists (the QEMU section `qemu/run.sh` makes it a loop device):
//!
//! - `open`: the device opens exclusively, and a second exclusive open gets `EBUSY`;
//! - `plain`: a page written at sector 0 reads back the same;
//! - `key`: the key starts as an AES-256-XTS inline key (blk-crypto, or its fallback in QEMU),
//!   and a second key gets `EBUSY`;
//! - `write`: an extent of four encrypted pages is written with two bios under one plug, and
//!   waited for with `wait_on_bit` (`Io::done` clears the bit);
//! - `ciphertext`: the extent read without the key equals `xts(aes)` of each plain page, with
//!   the page number (the data unit number) as IV;
//! - `decrypt`: the extent read with the key equals the plain pages;
//! - `bio`: zero and 257 pages, more pages than allocated, a crypt context at a sector inside
//!   a data unit and a second crypt context get `EINVAL`;
//! - `drain`: the device is dropped right after an asynchronous write is submitted; the drop
//!   waits until the write has completed (its `Io::end_io` has run), and its `Io::done`
//!   follows on its own;
//! - `reopen`: dropping the device gave up the exclusive claim at once, so it opens
//!   exclusively again before insmod returns;
//! - `extent ...`: the extent writeback checks of `extent.rs` (`lunar::block::extent`), plain and
//!   with software encryption.
//!
//! Without the device it prints `BLKIO device skipped`. It ends with `blkio ok`; a failed check
//! fails the load, after waiting for every `Io::done` that it started.

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicUsize,
    Ordering, //
};

use lunar::{
    block::io::{
        self,
        Bdev,
        Bio,
        CryptoMode,
        InlineKey,
        Io,
        KeyType,
        Op,
        Open, //
    },
    crypto::{
        key_rejected,
        provisioning_key,
        KeySpec,
        Secret,
        Skcipher, //
    },
    mm::{
        Page,
        PAGE_SIZE, //
    },
    prelude::*,
    sync::{
        wait_on_bit,
        wake_up_bit,
        Arc, //
    }, //
};

mod ffi;

mod extent;

lunar::module! {
    type: Blkio,
    name: "lunar_blkio",
    description: "Block I/O, inline encryption and keyring sample on the lunar crate",
}

const PATH: &CStr = c"/dev/lunar_blkio";
const KEY_SIZE: usize = 64;
// The encrypted extent: pages FIRST to FIRST + EXTENT - 1 of the device. Its data unit number is
// the page number, so data unit size and page size are the same.
const FIRST: u64 = 8;
const EXTENT: usize = 4;
const PAGE_SECTORS: u64 = (PAGE_SIZE / 512) as u64;
// Bit of Extent::flags that is set while the extent is being written.
const BUSY: u32 = 0;

/// An extent being written: its first page number, its pages, and the busy bit that `done`
/// clears.
struct Extent {
    first: u64,
    pages: KVec<Page>,
    ended: AtomicBool,
    flags: AtomicUsize,
    result: AtomicI32,
}

impl Io for Extent {
    fn pages(&self) -> &[Page] {
        &self.pages
    }

    fn end_io(&self, _result: Result) {
        self.ended.store(true, Ordering::Release);
    }

    fn done(this: Arc<Self>, result: Result) {
        let errno = match result {
            Ok(()) => 0,
            Err(error) => error.to_errno(),
        };
        this.result.store(errno, Ordering::Relaxed);
        this.flags.fetch_and(!(1 << BUSY), Ordering::Release);
        wake_up_bit(&this.flags, BUSY);
    }
}

/// Waits for every `Io::done` of the module when init returns, also on an error path: the
/// kernel frees a module whose init failed even while its bios hold it.
struct Flush;

impl Drop for Flush {
    fn drop(&mut self) {
        io::flush();
    }
}

fn check(name: &str, ok: bool) -> Result {
    if ok {
        pr_info!("BLKIO {} ok\n", name);
        Ok(())
    } else {
        pr_err!("BLKIO {} FAIL\n", name);
        Err(EINVAL)
    }
}

fn rejected<const N: usize>(id: i32, spec: KeySpec, out: &mut Secret<N>) -> bool {
    provisioning_key(id, spec, out) == Err(key_rejected()) && out.is_empty()
}

fn check_keys(keys: &ffi::Keys, key: &mut Secret<KEY_SIZE>) -> Result {
    let mut small = Secret::<32>::new();
    let copied = provisioning_key(keys.v2, KeySpec::Identifier, key).is_ok()
        && key.len() == KEY_SIZE
        && key
            .as_bytes()
            .iter()
            .enumerate()
            .all(|(i, byte)| *byte == (i * 7 + 3) as u8);
    let mut other = Secret::<KEY_SIZE>::new();
    check(
        "keys",
        copied
            && rejected(keys.v1, KeySpec::Identifier, &mut other)
            && rejected(keys.v2, KeySpec::Descriptor, &mut other)
            && rejected(keys.user, KeySpec::Identifier, &mut other)
            && rejected(keys.v2, KeySpec::Identifier, &mut small),
    )
}

// Byte j of plain page n of the tests.
fn plain(n: u64) -> Result<KVec<u8>> {
    let mut bytes = KVec::with_capacity(PAGE_SIZE, GFP_KERNEL)?;
    for j in 0..PAGE_SIZE {
        bytes.push((n as usize * 31 + j * 13) as u8, GFP_KERNEL)?;
    }
    Ok(bytes)
}

fn contents(page: &Page) -> Result<KVec<u8>> {
    let mut bytes = KVec::from_elem(0u8, PAGE_SIZE, GFP_KERNEL)?;
    page.read(0, &mut bytes)?;
    Ok(bytes)
}

fn page_of(bytes: &[u8]) -> Result<Page> {
    let page = Page::alloc()?;
    page.write(0, bytes)?;
    Ok(page)
}

// The XTS IV of data unit `dun`, as blk-crypto builds it: the number in little-endian order,
// zero-padded to 16 bytes.
fn iv_of(dun: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(&dun.to_le_bytes());
    iv
}

fn check_cipher(tfm: &Skcipher) -> Result {
    let text = plain(1)?;
    let src = page_of(&text)?;
    let sealed = Page::alloc()?;
    let opened = Page::alloc()?;
    let mut req = tfm.request()?;
    let mut iv = iv_of(1);
    req.encrypt(&src, &sealed, &mut iv)?;
    let mut iv = iv_of(1);
    req.decrypt(&sealed, &opened, &mut iv)?;
    let mut short = [0u8; 8];
    check(
        "cipher",
        tfm.iv_size() == 16
            && contents(&sealed)?[..] != text[..]
            && contents(&opened)?[..] == text[..]
            && req.encrypt(&src, &sealed, &mut short) == Err(EINVAL),
    )
}

// GKI zeroes every allocation by default (CONFIG_INIT_ON_ALLOC_DEFAULT_ON), which hides a
// missing __GFP_ZERO: boot with init_on_alloc=0 for this check to guard the zeroing.
fn check_bulk() -> Result {
    let mut pages = KVec::with_capacity(40, GFP_KERNEL)?;
    Page::alloc_into(&mut pages, 40)?;
    let mut zeroed = true;
    for page in pages.iter() {
        zeroed &= contents(page)?.iter().all(|&byte| byte == 0);
    }
    check("bulk", pages.len() == 40 && zeroed)
}

// Reads `count` pages from page `first` of the device, decrypted with its key when `crypt`.
fn read(bdev: &Bdev, first: u64, count: usize, crypt: bool) -> Result<KVec<Page>> {
    let mut pages = KVec::with_capacity(count, GFP_KERNEL)?;
    for _ in 0..count {
        pages.push(Page::alloc()?, GFP_KERNEL)?;
    }
    let mut bio = Bio::new(bdev, Op::Read, first * PAGE_SECTORS, count)?;
    if crypt {
        bio.crypt()?;
    }
    bio.wait(&pages)?;
    Ok(pages)
}

fn extent(first: u64, count: usize) -> Result<Arc<Extent>> {
    let mut pages = KVec::with_capacity(count, GFP_KERNEL)?;
    for i in 0..count {
        pages.push(page_of(&plain(first + i as u64)?)?, GFP_KERNEL)?;
    }
    Ok(Arc::new(
        Extent {
            first,
            pages,
            ended: AtomicBool::new(false),
            flags: AtomicUsize::new(1 << BUSY),
            result: AtomicI32::new(-1),
        },
        GFP_KERNEL,
    )?)
}

// Waits for the done of a submitted extent; true when its write succeeded.
fn finished(extent: &Extent) -> bool {
    wait_on_bit(&extent.flags, BUSY);
    extent.result.load(Ordering::Relaxed) == 0
}

// Writes the extent in two encrypted bios of two pages under one plug and waits for both,
// also for the first one when the second fails to submit.
fn write_extent(bdev: &Bdev) -> Result<bool> {
    let half = EXTENT / 2;
    let halves = [extent(FIRST, half)?, extent(FIRST + half as u64, half)?];
    let mut submitted = 0;
    let result = io::with_plug(|| -> Result {
        for half_extent in halves.iter() {
            let sector = half_extent.first * PAGE_SECTORS;
            let mut bio = Bio::new(bdev, Op::Write, sector, half)?;
            bio.crypt()?;
            bio.submit(half_extent.clone())?;
            submitted += 1;
        }
        Ok(())
    });
    let mut ok = true;
    for half_extent in halves.iter().take(submitted) {
        ok &= finished(half_extent);
    }
    result?;
    Ok(ok)
}

fn check_device(
    module: &'static ThisModule,
    mut bdev: Bdev,
    key: &Secret<KEY_SIZE>,
    tfm: &Skcipher,
) -> Result {
    let size = (FIRST + 2 * EXTENT as u64) * PAGE_SIZE as u64;
    check(
        "open",
        bdev.nr_bytes() >= size
            && bdev.major() == 7
            && matches!(
                Bdev::open(module, PATH, Open::Exclusive),
                Err(error) if error == EBUSY
            ),
    )?;

    let text = plain(0)?;
    Bio::new(&bdev, Op::Write, 0, 1)?.wait(&[page_of(&text)?])?;
    let back = read(&bdev, 0, 1, false)?;
    check("plain", contents(&back[0])?[..] == text[..])?;

    let inline = |raw| InlineKey {
        raw,
        kind: KeyType::Standard,
        mode: CryptoMode::Aes256Xts,
        dun_bytes: 8,
        unit: PAGE_SIZE as u32,
    };
    bdev.start_key(inline(key.as_bytes()))?;
    check("key", bdev.start_key(inline(key.as_bytes())) == Err(EBUSY))?;

    check("write", write_extent(&bdev)?)?;

    let sealed = read(&bdev, FIRST, EXTENT, false)?;
    let mut req = tfm.request()?;
    let expected = Page::alloc()?;
    let mut same = true;
    for (i, page) in sealed.iter().enumerate() {
        let n = FIRST + i as u64;
        let mut iv = iv_of(n);
        req.encrypt(&page_of(&plain(n)?)?, &expected, &mut iv)?;
        let got = contents(page)?;
        same &= got[..] == contents(&expected)?[..] && got[..] != plain(n)?[..];
    }
    check("ciphertext", same)?;

    let opened = read(&bdev, FIRST, EXTENT, true)?;
    let mut same = true;
    for (i, page) in opened.iter().enumerate() {
        same &= contents(page)?[..] == plain(FIRST + i as u64)?[..];
    }
    check("decrypt", same)?;

    let pages = [Page::alloc()?, Page::alloc()?];
    let mut twice = Bio::new(&bdev, Op::Read, 0, 1)?;
    check(
        "bio",
        Bio::new(&bdev, Op::Read, 0, 0).is_err()
            && Bio::new(&bdev, Op::Read, 0, 257).is_err()
            && Bio::new(&bdev, Op::Read, 0, 1)?.wait(&pages) == Err(EINVAL)
            && Bio::new(&bdev, Op::Read, 1, 1)?.crypt() == Err(EINVAL)
            && twice.crypt().is_ok()
            && twice.crypt() == Err(EINVAL),
    )?;
    drop(twice);

    // The second extent, written while the device is dropped.
    let last = extent(FIRST + EXTENT as u64, EXTENT)?;
    let mut bio = Bio::new(&bdev, Op::Write, last.first * PAGE_SECTORS, EXTENT)?;
    bio.crypt()?;
    bio.submit(last.clone())?;
    drop(bdev);
    let ended = last.ended.load(Ordering::Acquire);
    check("drain", ended && finished(&last))?;

    check("reopen", Bdev::open(module, PATH, Open::Exclusive).is_ok())
}

struct Blkio;

impl lunar::Module for Blkio {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let _flush = Flush;
        let keys = ffi::Keys::add()?;
        let mut key = Secret::<KEY_SIZE>::new();
        check_keys(&keys, &mut key)?;
        drop(keys);

        let mut tfm = Skcipher::new(c"xts(aes)")?;
        tfm.set_key(key.as_bytes())?;
        check_cipher(&tfm)?;

        let flags = AtomicUsize::new(0);
        wait_on_bit(&flags, BUSY);
        check("bit", true)?;
        check_bulk()?;

        match Bdev::open(module, PATH, Open::Exclusive) {
            Ok(bdev) => {
                check_device(module, bdev, &key, &tfm)?;
                extent::check_extents(module)?;
            }
            Err(error) if error == ENOENT => pr_info!("BLKIO device skipped\n"),
            Err(error) => {
                pr_err!("BLKIO open FAIL {:?}\n", error);
                return Err(error);
            }
        }
        key.clear();
        pr_info!("blkio ok\n");
        Ok(Blkio)
    }
}

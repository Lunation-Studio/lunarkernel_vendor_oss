// SPDX-License-Identifier: GPL-2.0

//! Extent writeback to a block device: disk space, bios, encryption and an admission gate
//! (android16-6.12, `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`).
//!
//! A [`Disk`] is a block device cut into extents of [`SIZE`] bytes. Its logical space is mapped
//! onto ranges of the device ([`Range`], as user space lays it out, for example over the blocks
//! of a pinned file), a bitmap hands out free extents ([`Disk::alloc`]), and the extents are
//! written as they are ([`Cipher::Plain`]), encrypted in software with `xts(aes)` and a random
//! key ([`Cipher::Soft`]) or with an inline key of the storage ([`Cipher::Inline`]). An [`Io`]
//! holds the pages of one extent, or of some of its pages, for one bio; its [`Owner`] hears
//! about the end. Every `Io` holds a [`Ticket`] of the disk's gate, so [`Disk::drain`] can wait
//! until no I/O holds the disk any more, and [`Disk::stop`] can refuse new I/O. The core knows
//! nothing about what the extents hold.
//!
//! ```ignore
//! use lunar::block::extent::{self, Cipher, Disk, Io, Owner, Range, Setup};
//! use lunar::block::io::{Op, Open};
//!
//! struct Writeback;
//!
//! impl Owner for Writeback {
//!     // On the write workqueue of lunar, where it may sleep.
//!     fn done(io: Arc<Io<Self>>, result: Result) {
//!         if result.is_err() {
//!             pr_warn!("extent {} failed\n", io.eid());
//!         }
//!         io.disk().release(io.eid());
//!     }
//! }
//!
//! let mut setup = Setup::open(module, c"/dev/block/by-name/wb", Open::Shared)?;
//! setup.size(size)?;
//! setup.cipher(Cipher::Soft)?;
//! let disk = setup.finish(&[Range { physical: 0, length: size }])?;
//!
//! let ticket = disk.enter().ok_or(ENODEV)?;
//! let eid = disk.alloc().ok_or(ENOSPC)?;
//! let io = Io::new(&disk, ticket, eid, 0, extent::PAGES, None, Writeback)?;
//! io.write_at(0, obj)?;
//! io.zero_from(obj.len())?;
//! io.prepare(Op::Write)?.submit()?;
//! // ...
//! disk.drain(|n| pr_warn!("waiting for {} I/Os\n", n));
//! drop(disk);
//! ```
//!
//! The same in C:
//!
//! ```c
//! file = filp_open_block("/dev/block/by-name/wb", O_RDWR | O_LARGEFILE, 0);
//! map = kvzalloc(BITS_TO_LONGS(size >> EXT_SHIFT) * sizeof(long), GFP_KERNEL);
//! tfm = crypto_alloc_skcipher("xts(aes)", 0, 0);
//! get_random_bytes(key, 64);
//! crypto_skcipher_setkey(tfm, key, 64);
//! memzero_explicit(key, 64);
//! /* targets: { .pofs = 0, .lofs = 0, .len = size >> SECTOR_SHIFT } */
//!
//! atomic_inc(&nr_io);
//! eid = alloc_ext(map);                   /* find_next_zero_bit(), test_and_set_bit() */
//! io = kzalloc(sizeof(*io), GFP_NOIO);
//! alloc_pages_bulk_array(GFP_NOIO, EXT_PAGES, io->pages);
//! copy_obj(io, 0, obj, len);
//! zero_tail(io, len);
//! encrypt each page into io->crypt_pages[i] with the IV le64(eid * EXT_PAGES + i);
//! bio = bio_alloc(file_bdev(file), EXT_PAGES, REQ_OP_WRITE, GFP_NOIO);
//! bio->bi_iter.bi_sector = map_sector(targets, eid * EXT_SECTORS);
//! bio_add_page(bio, io->crypt_pages[i], PAGE_SIZE, 0) for each page;
//! bio->bi_end_io = end_io;                /* queue_work(write_wq, &io->work) */
//! submit_bio(bio);
//! /* work: ...; clear_bit_unlock(eid, map); free pages, kfree(io);
//!  *       if (atomic_dec_and_test(&nr_io)) wake_up_var(&nr_io); */
//! while (!wait_var_event_timeout(&nr_io, !atomic_read_acquire(&nr_io), 30 * HZ))
//!         pr_warn("waiting for %d I/Os\n", atomic_read(&nr_io));
//! crypto_free_skcipher(tfm);
//! filp_close(file, NULL);
//! ```

use crate::{
    block::io::{
        self as bio,
        Bdev,
        Bio,
        CryptoMode,
        InlineKey,
        KeyType,
        Op,
        Open,
        MAX_KEY_SIZE, //
    },
    crypto::{
        provisioning_key,
        KeySpec,
        Secret,
        Skcipher, //
    },
    mm::{
        noio,
        Page,
        PAGE_SHIFT,
        PAGE_SIZE, //
    },
    prelude::*,
    sync::{
        new_spinlock,
        wait_var_timeout,
        wake_up_var,
        Arc,
        SpinLock, //
    },
    time::msecs_to_jiffies, //
};
use core::sync::atomic::{
    AtomicU32,
    AtomicUsize,
    Ordering, //
};

/// log2 of the extent size: 32 KiB, or two pages when a page is larger (C
/// `ZGROUP_EXT_SHIFT`).
pub const SHIFT: u32 = if PAGE_SHIFT < 15 {
    15
} else {
    PAGE_SHIFT as u32 + 1
};

/// The extent size in bytes (C `ZGROUP_EXT_SIZE`).
pub const SIZE: usize = 1 << SHIFT;

/// The pages of an extent (C `ZGROUP_PAGE_PER_EXT`).
pub const PAGES: usize = SIZE >> PAGE_SHIFT;

/// The 512-byte sectors of an extent (C `ZGROUP_SEC_PER_EXT`).
pub const SECTORS: u64 = (SIZE >> 9) as u64;

// The most spare pages that a Pool keeps (C ZGROUP_POOL_NR).
const POOL_PAGES: usize = 64;
// The gate word: STOP in the top bit, the number of tickets below it.
const STOP: usize = 1 << (usize::BITS - 1);
const COUNT: usize = !STOP;
// How often Disk::drain calls its warn callback while it waits, in milliseconds.
const DRAIN_WARN_MS: u32 = 30_000;
// The IV size of xts(aes).
const IV_SIZE: usize = 16;

/// A range of the block device that holds a part of the extents, in bytes: the logical space of
/// a [`Disk`] is its ranges one after the other, in the order given (C `struct
/// zgroup_target_info`, `lofs` being the sum of the lengths before it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The start of the range on the device, a multiple of `PAGE_SIZE`.
    pub physical: u64,
    /// The length of the range, a multiple of [`SIZE`].
    pub length: u64,
}

/// How a [`Disk`] encrypts its extents ([`Setup::cipher`]). There is no fallback: a cipher
/// that cannot be set up fails the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    /// No encryption (C `crypto_info` without bit 0).
    Plain,
    /// `xts(aes)` in software with a random 64-byte key of this disk alone, cleared once set;
    /// the IV of a page is its logical page number, `eid * PAGES + page`, in 16 bytes, little
    /// endian (C `zgroup_alloc_tfm()`, `zgroup_crypt_page()`).
    Soft,
    /// The inline encryption of the storage with the hardware-wrapped AES-256-XTS key of the
    /// fscrypt-provisioning key with serial `key` (v2 policy), 8 DUN bytes and page-sized data
    /// units; the DUN of a page is its physical sector divided by the sectors of a page (C
    /// `zgroup_init_key()`, `zgroup_crypt_set_ctx()`).
    ///
    /// The key must be dedicated to this use. Freed extents are never discarded, so their
    /// ciphertext stays readable wherever the key is provisioned again, and a key that also
    /// encrypts files on the same storage can repeat (key, DUN) pairs.
    Inline {
        /// The serial of the fscrypt-provisioning key.
        key: i32,
    },
}

/// The encryption of a [`Disk`], as [`Disk::kind`] reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// [`Cipher::Plain`].
    Plain,
    /// [`Cipher::Soft`].
    Soft,
    /// [`Cipher::Inline`].
    Inline,
}

/// A [`Disk`] being set up: the device is open, the size and cipher are set in steps, so that
/// the caller keeps its own error order, and [`Setup::finish`] adds the ranges. Dropping it
/// closes the device (C `zgroup_bdev_free()` on an error path of `zgroup_set_bdev()`).
///
/// ```ignore
/// // C: zgroup_blk_dev_init(d, info);    /* open, bitmap */
/// //    zgroup_crypt_init(d, info);
/// //    zgroup_table_init(&d->table, info, targets);
/// let mut setup = Setup::open(module, path, Open::Shared)?;
/// setup.size(size)?;
/// setup.cipher(Cipher::Inline { key })?;
/// let disk = setup.finish(&targets)?;
/// ```
pub struct Setup {
    bdev: Bdev,
    size: u64,
    map: Option<KVVec<AtomicUsize>>,
    tfm: Option<Skcipher>,
    kind: Option<Kind>,
}

impl Setup {
    /// Opens the block device at `path` with the credentials of the calling task, as
    /// [`Bdev::open`] does (`ENOTBLK`, `EBUSY`, `EPERM` from a kernel thread). `module` is the
    /// module of the [`Owner`]s of the disk's I/O. May sleep.
    ///
    /// ```ignore
    /// // C: file = filp_open_block(path, O_RDWR | O_LARGEFILE, 0);
    /// let mut setup = Setup::open(module, path, Open::Shared)?;
    /// ```
    pub fn open(module: &'static ThisModule, path: &CStr, open: Open) -> Result<Self> {
        Ok(Self {
            bdev: Bdev::open(module, path, open)?,
            size: 0,
            map: None,
            tfm: None,
            kind: None,
        })
    }

    /// Sets the size of the disk in bytes and allocates its bitmap of free extents, once:
    /// `EINVAL` for a second call, a size that is not a multiple of [`SIZE`] or more than
    /// `u32::MAX` extents; `ENOMEM`. The device is not asked for its size, as in C. May sleep.
    ///
    /// ```ignore
    /// // C: d->nr_exts = size >> ZGROUP_EXT_SHIFT;
    /// //    d->ext_map = kvzalloc(ZGROUP_BITMAP_SIZE(d->nr_exts), GFP_KERNEL);
    /// setup.size(size)?;
    /// ```
    pub fn size(&mut self, size: u64) -> Result {
        if self.map.is_some() || size % SIZE as u64 != 0 {
            return Err(EINVAL);
        }
        let extents = u32::try_from(size >> SHIFT).map_err(|_| EINVAL)?;
        let words = (extents as usize).div_ceil(usize::BITS as usize);
        let mut map = KVVec::with_capacity(words, GFP_KERNEL)?;
        for _ in 0..words {
            map.push(AtomicUsize::new(0), GFP_KERNEL)?;
        }
        self.size = size;
        self.map = Some(map);
        Ok(())
    }

    /// Sets the cipher of the disk, once (`EINVAL` for a second call); [`Cipher::Plain`] when
    /// it is never called. [`Cipher::Soft`] fails with the error of `Skcipher::new` (`ENOENT`
    /// without `xts(aes)`), of the random pool (`ERESTARTSYS` when a signal interrupts the
    /// wait for it) or of the key. [`Cipher::Inline`] fails with the error of
    /// [`provisioning_key`] (`EINVAL` for a serial below 1) or of [`Bdev::start_key`]
    /// (`EOPNOTSUPP` without inline encryption). Key bytes are cleared on every path. May sleep.
    ///
    /// ```ignore
    /// // C: zgroup_crypt_init(d, info);
    /// setup.cipher(Cipher::Soft)?;
    /// ```
    pub fn cipher(&mut self, cipher: Cipher) -> Result {
        if self.kind.is_some() {
            return Err(EINVAL);
        }
        let kind = match cipher {
            Cipher::Plain => Kind::Plain,
            Cipher::Soft => {
                self.tfm = Some(soft_key()?);
                Kind::Soft
            }
            Cipher::Inline { key } => {
                inline_key(&mut self.bdev, key)?;
                Kind::Inline
            }
        };
        self.kind = Some(kind);
        Ok(())
    }

    /// Adds the ranges of the device that hold the extents and returns the disk. `EINVAL`
    /// without [`Setup::size`], for no range, a range whose start is not a multiple of
    /// `PAGE_SIZE` or whose length is not a multiple of [`SIZE`], or lengths whose sum is not
    /// the size, for ranges that overlap or end past the end of the device (C took both and
    /// failed the bios of such an extent with `EIO`, or mapped two extents onto the same
    /// sectors); `ENOMEM`. On an error the device is closed. May sleep.
    ///
    /// ```ignore
    /// // C: zgroup_table_init(&d->table, info, targets);
    /// let disk = setup.finish(&[Range { physical: 0, length: size }])?;
    /// ```
    pub fn finish(self, targets: &[Range]) -> Result<Arc<Disk>> {
        let Self {
            bdev,
            size,
            map,
            tfm,
            kind,
        } = self;
        let map = map.ok_or(EINVAL)?;
        if targets.is_empty() {
            return Err(EINVAL);
        }
        let mut sum = 0u64;
        for target in targets {
            if target.physical % PAGE_SIZE as u64 != 0
                || target.length % SIZE as u64 != 0
                || target.physical.checked_add(target.length).is_none()
            {
                return Err(EINVAL);
            }
            sum = sum.checked_add(target.length).ok_or(EINVAL)?;
        }
        if sum != size {
            return Err(EINVAL);
        }
        check_layout(&bdev, targets)?;
        let mut ranges = KVVec::with_capacity(targets.len(), GFP_KERNEL)?;
        let mut starts = KVVec::with_capacity(targets.len(), GFP_KERNEL)?;
        let mut start = 0u64;
        for target in targets {
            ranges.push(*target, GFP_KERNEL)?;
            starts.push(start, GFP_KERNEL)?;
            start += target.length;
        }
        let gate = Arc::new(
            Gate {
                word: AtomicUsize::new(0),
            },
            GFP_KERNEL,
        )?;
        Ok(Arc::new(
            Disk {
                bdev,
                tfm,
                kind: kind.unwrap_or(Kind::Plain),
                size,
                extents: (size >> SHIFT) as u32,
                map,
                hint: AtomicU32::new(0),
                targets: ranges,
                starts,
                gate,
            },
            GFP_KERNEL,
        )?)
    }
}

// The admission gate of a Disk, in an allocation of its own that the tickets hold, so that the
// last ticket can wake a drain after the disk is gone.
struct Gate {
    word: AtomicUsize,
}

impl Gate {
    // One wait of Disk::drain: true once no ticket is left, false after DRAIN_WARN_MS.
    fn wait_idle(&self) -> bool {
        let idle = || self.word.load(Ordering::Acquire) & COUNT == 0;
        wait_var_timeout(&self.word, msecs_to_jiffies(DRAIN_WARN_MS), idle)
    }
}

/// Extents on a block device ([`Setup`]): the map of their logical space onto the device, the
/// bitmap of free extents, the cipher and the admission gate (C `struct zgroup_bdev` and the
/// `nr_io` count). The last `Arc` closes the device after waiting for its bios, evicting its
/// inline key ([`Bdev`]'s drop): drop it in process context or in [`Owner::done`], never in
/// [`Owner::end_io`] or under a spinlock. Callers [`drain`](Disk::drain) before dropping their
/// own `Arc`, so that it is the last one.
pub struct Disk {
    bdev: Bdev,
    tfm: Option<Skcipher>,
    kind: Kind,
    size: u64,
    extents: u32,
    map: KVVec<AtomicUsize>,
    hint: AtomicU32,
    targets: KVVec<Range>,
    // The logical byte offset of each target.
    starts: KVVec<u64>,
    gate: Arc<Gate>,
}

impl Disk {
    /// The number of extents (C `d->nr_exts`).
    pub fn extents(&self) -> u32 {
        self.extents
    }

    /// The size in bytes, as given to [`Setup::size`] (C `d->dev_sz`).
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The ranges, as given to [`Setup::finish`] (C `zgroup_get_bdev()` copies them out).
    pub fn targets(&self) -> &[Range] {
        &self.targets
    }

    /// The cipher.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The major number of the device (C `MAJOR(bdev->bd_dev)`).
    pub fn major(&self) -> u32 {
        self.bdev.major()
    }

    /// The minor number of the device (C `MINOR(bdev->bd_dev)`).
    pub fn minor(&self) -> u32 {
        self.bdev.minor()
    }

    /// Takes a free extent, searching from the last one taken and wrapping around; `None` when
    /// all are taken. Reads of the extent's previous user happen before (acquire). Any context.
    ///
    /// ```ignore
    /// // C: eid = zgroup_alloc_ext(d);    /* find_next_zero_bit_wrap(), test_and_set_bit() */
    /// //    if (eid < 0)
    /// //            return -ENOSPC;
    /// let eid = disk.alloc().ok_or(ENOSPC)?;
    /// ```
    pub fn alloc(&self) -> Option<u32> {
        loop {
            let eid = self.next_zero(self.hint.load(Ordering::Relaxed) as usize)?;
            let (word, mask) = bit_of(eid);
            if self.map[word].fetch_or(mask, Ordering::Acquire) & mask == 0 {
                self.hint.store(eid as u32, Ordering::Relaxed);
                return Some(eid as u32);
            }
        }
    }

    /// Gives extent `eid` back, after every access of the caller to it (release). An `eid`
    /// past the disk does nothing. Any context.
    ///
    /// ```ignore
    /// // C: clear_bit_unlock(eid, d->ext_map);
    /// disk.release(eid);
    /// ```
    pub fn release(&self, eid: u32) {
        let (word, mask) = bit_of(eid as usize);
        if let Some(word) = self.map.get(word) {
            word.fetch_and(!mask, Ordering::Release);
        }
    }

    /// The sector of the device that holds page `page` of extent `eid`: the logical offset
    /// `eid * SIZE + page * PAGE_SIZE` mapped through the ranges with a binary search (C
    /// `zgroup_map_sector()`).
    pub fn sector(&self, eid: u32, page: usize) -> u64 {
        let logical = eid as u64 * SIZE as u64 + (page * PAGE_SIZE) as u64;
        let (mut lo, mut hi) = (0, self.targets.len() - 1);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.starts[mid] + self.targets[mid].length > logical {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        (self.targets[lo].physical + (logical - self.starts[lo])) >> 9
    }

    /// Admits one I/O: a [`Ticket`] that [`drain`](Disk::drain) waits for, or `None` once
    /// [`stop`](Disk::stop) was called. Never sleeps and never drops a disk, so it may be
    /// called under a spinlock.
    ///
    /// ```ignore
    /// // C: atomic_inc(&zgroup->nr_io);
    /// let ticket = disk.enter().ok_or(ENODEV)?;
    /// ```
    pub fn enter(&self) -> Option<Ticket> {
        let mut word = self.gate.word.load(Ordering::Relaxed);
        loop {
            if word & STOP != 0 || word & COUNT == COUNT {
                return None;
            }
            match self.gate.word.compare_exchange_weak(
                word,
                word + 1,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(now) => word = now,
            }
        }
        Some(Ticket {
            gate: self.gate.clone(),
        })
    }

    /// Makes every later [`enter`](Disk::enter) fail, for good; tickets already out stay
    /// valid. Call [`drain`](Disk::drain) next to wait for them.
    pub fn stop(&self) {
        self.gate.word.fetch_or(STOP, Ordering::SeqCst);
    }

    /// The number of tickets out (C `atomic_read(&zgroup->nr_io)`).
    pub fn pending(&self) -> usize {
        self.gate.word.load(Ordering::Relaxed) & COUNT
    }

    /// Sleeps, uninterruptibly, until no ticket is out, calling `warn` with the number left
    /// after every 30 s of waiting. It does not stop the gate: new tickets may be taken while
    /// it waits, and the disk stays usable after. An [`Io`] gives its ticket back after its
    /// reference to the disk, so once this returns no `Io` holds the disk. May sleep; must not
    /// be called while holding a ticket or from [`Owner::done`].
    ///
    /// ```ignore
    /// // C: zgroup_wait_io(zgroup);
    /// disk.drain(|n| pr_warn!("waiting for {} I/Os\n", n));
    /// ```
    pub fn drain(&self, mut warn: impl FnMut(usize)) {
        while !self.gate.wait_idle() {
            warn(self.pending());
        }
    }

    // C find_next_zero_bit_wrap(): the first free extent from `from` to the end, else from the
    // start to `from`.
    fn next_zero(&self, from: usize) -> Option<usize> {
        let end = self.extents as usize;
        self.zero_in(from, end)
            .or_else(|| self.zero_in(0, from.min(end)))
    }

    // The first clear bit of the map in start..end.
    fn zero_in(&self, start: usize, end: usize) -> Option<usize> {
        let bits = usize::BITS as usize;
        let mut at = start;
        while at < end {
            let word = at / bits;
            let free = !self.map[word].load(Ordering::Relaxed) & (usize::MAX << (at % bits));
            if free != 0 {
                let bit = word * bits + free.trailing_zeros() as usize;
                return (bit < end).then_some(bit);
            }
            at = (word + 1) * bits;
        }
        None
    }

    // Encrypts the plain pages into the bounce pages, `first` being the logical page number of
    // the first (Soft only).
    fn encrypt(&self, pages: &Pages, first: u64) -> Result {
        let Some(tfm) = &self.tfm else {
            return Ok(());
        };
        let mut req = tfm.request()?;
        let bounce = pages.bounce.iter().flatten();
        for (i, (plain, bounce)) in pages.plain.iter().zip(bounce).enumerate() {
            req.encrypt(plain, bounce, &mut iv_of(first + i as u64))?;
        }
        Ok(())
    }

    // Decrypts the bounce pages into the plain pages, as encrypt encrypts (Soft only).
    fn decrypt(&self, pages: &Pages, first: u64) -> Result {
        let Some(tfm) = &self.tfm else {
            return Ok(());
        };
        let mut req = tfm.request()?;
        let bounce = pages.bounce.iter().flatten();
        for (i, (plain, bounce)) in pages.plain.iter().zip(bounce).enumerate() {
            req.decrypt(bounce, plain, &mut iv_of(first + i as u64))?;
        }
        Ok(())
    }
}

/// One admitted I/O of a [`Disk`] ([`Disk::enter`]); dropping it gives it back and wakes a
/// [`Disk::drain`] that waits for the last one (C `atomic_dec_and_test(&zgroup->nr_io)` and
/// `wake_up_var()`). It holds the gate of the disk, not the disk, so dropping it never closes
/// the device and is allowed in any context, also under a spinlock.
pub struct Ticket {
    gate: Arc<Gate>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // Fully ordered: everything the holder did comes before a drain sees the count drop.
        // The wake only hashes the address; the gate lives on in our Arc until after it.
        if self.gate.word.fetch_sub(1, Ordering::SeqCst) & COUNT == 1 {
            wake_up_var(&self.gate.word);
        }
    }
}

/// Spare pages that the [`Io`]s of one batch hand on to each other: up to 64 pages, behind a
/// spinlock (C `struct zgroup_pool`). A page from the pool holds what its last user left in it,
/// unlike a new page, which is zeroed; [`Io::zero_from`] clears the tail of an extent.
///
/// ```ignore
/// // C: zgroup_init_pool(plug);  ...  zgroup_put_pool(plug->pool);
/// let pool = Pool::new()?;
/// let io = Io::new(&disk, ticket, eid, 0, extent::PAGES, Some(&pool), owner)?;
/// ```
#[pin_data]
pub struct Pool {
    #[pin]
    pages: SpinLock<KVec<Page>>,
}

impl Pool {
    /// An empty pool, allocated as with `GFP_NOIO`; `ENOMEM`. May sleep.
    pub fn new() -> Result<Arc<Self>> {
        noio(|| {
            let spare = KVec::with_capacity(POOL_PAGES, GFP_KERNEL)?;
            Arc::pin_init(
                pin_init!(Self {
                    pages <- new_spinlock!(spare, "lunar_extent_pool"),
                }),
                GFP_KERNEL,
            )
        })
    }

    // Moves spare pages into `pages` until it holds `nr`.
    fn take(&self, pages: &mut KVec<Page>, nr: usize) {
        let mut spare = self.pages.lock();
        while pages.len() < nr {
            let Some(page) = spare.pop() else {
                break;
            };
            // `pages` has room for nr pages.
            let _ = pages.push_within_capacity(page);
        }
    }

    // Keeps pages from `pages` until the pool is full; the rest stay in `pages`.
    fn give(&self, pages: &mut KVec<Page>) {
        let mut spare = self.pages.lock();
        while spare.len() < POOL_PAGES {
            let Some(page) = pages.pop() else {
                break;
            };
            // The pool was allocated with room for POOL_PAGES pages.
            let _ = spare.push_within_capacity(page);
        }
    }
}

/// The owner of the [`Io`]s of a [`Disk`]: what they carry for the caller, and the callbacks of
/// their bios. The rules of [`block::io::Io`](bio::Io) apply.
pub trait Owner: Sized + Send + Sync + 'static {
    /// Called when the bio of `io` completes, in the completion context, where it must not
    /// sleep (C `bi_end_io`). It must not drop an [`Io`] (see there). Does nothing unless
    /// implemented.
    fn end_io(io: &Io<Self>, result: Result) {
        let _ = (io, result);
    }

    /// Called once the bio of `io` has completed, on the read or the write workqueue of lunar,
    /// where it may sleep (C the work that `bi_end_io` queues). It may drop the last reference
    /// to the disk.
    fn done(io: Arc<Io<Self>>, result: Result);
}

// The pages of an Io; dropping it gives the plain pages to the pool, as many as it keeps, and
// frees the rest.
struct Pages {
    plain: KVec<Page>,
    // Soft only: the ciphertext of the plain pages, which the bio writes or reads. None
    // otherwise, which frees nothing on drop.
    bounce: Option<KVec<Page>>,
    pool: Option<Arc<Pool>>,
}

impl Pages {
    // Allocates `nr` plain pages, from the pool first, and on a Soft disk `nr` bounce pages.
    fn new(disk: &Disk, nr: usize, pool: Option<&Arc<Pool>>) -> Result<Self> {
        let mut pages = Self {
            plain: KVec::with_capacity(nr, GFP_KERNEL)?,
            bounce: None,
            pool: pool.cloned(),
        };
        if let Some(pool) = pool {
            pool.take(&mut pages.plain, nr);
        }
        Page::alloc_into(&mut pages.plain, nr)?;
        if disk.kind == Kind::Soft {
            let bounce = pages.bounce.insert(KVec::with_capacity(nr, GFP_KERNEL)?);
            Page::alloc_into(bounce, nr)?;
        }
        Ok(pages)
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        if let Some(pool) = &self.pool {
            pool.give(&mut self.plain);
        }
    }
}

/// The I/O of some pages of one extent: the plain pages, the bounce pages of a Soft disk, the
/// [`Ticket`] and the caller's [`Owner`] (C `struct zgroup_io`). Built with [`Io::new`], filled
/// or read with the copy helpers, and sent with [`Io::prepare`].
///
/// Dropping it drops, in this order, the owner, the pages (to the pool, as many as it keeps,
/// else freed), its reference to the disk and the ticket (C `zgroup_free_io()`). So when
/// [`Disk::drain`] returns, no `Io` holds the disk any more. Giving the pages back takes the
/// pool's spinlock with interrupts on, and the disk reference may be the last one, whose drop
/// sleeps: drop an `Io` in process context or in [`Owner::done`], never in
/// [`Owner::end_io`] or under a spinlock.
pub struct Io<T: Owner> {
    owner: T,
    pages: Pages,
    disk: Arc<Disk>,
    _ticket: Ticket,
    eid: u32,
    first: usize,
}

impl<T: Owner> Io<T> {
    /// The I/O of pages `first` to `first + nr - 1` of extent `eid`, with the plain pages
    /// taken from `pool` first, else newly allocated (zeroed), and on a Soft disk as many
    /// bounce pages. It holds `ticket` and a reference to `disk`. `EINVAL` unless `ticket` is a
    /// ticket of `disk`, `eid` an extent of it, `nr` at least 1 and `first + nr` at most
    /// [`PAGES`]; `ENOMEM`. Allocates as with `GFP_NOIO`. May sleep.
    ///
    /// ```ignore
    /// // C: zio = zgroup_alloc_io(zgroup, pool, eid, gid, kind);
    /// let io = Io::new(&disk, ticket, eid, 0, extent::PAGES, Some(&pool), owner)?;
    /// ```
    pub fn new(
        disk: &Arc<Disk>,
        ticket: Ticket,
        eid: u32,
        first: usize,
        nr: usize,
        pool: Option<&Arc<Pool>>,
        owner: T,
    ) -> Result<Arc<Self>> {
        if !Arc::ptr_eq(&ticket.gate, &disk.gate)
            || eid >= disk.extents
            || nr == 0
            || first.checked_add(nr).map_or(true, |end| end > PAGES)
        {
            return Err(EINVAL);
        }
        let pages = noio(|| Pages::new(disk, nr, pool))?;
        let io = Self {
            owner,
            pages,
            disk: disk.clone(),
            _ticket: ticket,
            eid,
            first,
        };
        Ok(noio(|| Arc::new(io, GFP_KERNEL))?)
    }

    /// The owner given to [`Io::new`].
    pub fn owner(&self) -> &T {
        &self.owner
    }

    /// The disk.
    pub fn disk(&self) -> &Arc<Disk> {
        &self.disk
    }

    /// The extent.
    pub fn eid(&self) -> u32 {
        self.eid
    }

    /// The first page of the extent that the I/O covers.
    pub fn first(&self) -> usize {
        self.first
    }

    /// The plain pages, from page [`first`](Io::first) of the extent on (C `zio->pages`).
    pub fn pages(&self) -> &[Page] {
        &self.pages.plain
    }

    /// Copies `data` into the plain pages at byte `offset` from the start of page
    /// [`first`](Io::first), across pages; `EINVAL` past the last page (C `zgroup_copy_obj()`
    /// writing).
    ///
    /// ```ignore
    /// // C: zgroup_copy_obj(zio, ofs, obj, size, false);
    /// io.write_at(ofs, obj)?;
    /// ```
    pub fn write_at(&self, offset: usize, data: &[u8]) -> Result {
        self.span(offset, data.len(), |page, at, from, len| {
            page.write(at, &data[from..from + len])
        })
    }

    /// Copies bytes from the plain pages at byte `offset` into `out`, as
    /// [`write_at`](Io::write_at) writes (C `zgroup_copy_obj()` reading).
    ///
    /// ```ignore
    /// // C: zgroup_copy_obj(zio, ofs, obj, size, true);
    /// io.read_at(ofs, obj)?;
    /// ```
    pub fn read_at(&self, offset: usize, out: &mut [u8]) -> Result {
        self.span(offset, out.len(), |page, at, from, len| {
            page.read(at, &mut out[from..from + len])
        })
    }

    /// Zeroes the plain pages from byte `offset` to the end; `EINVAL` past the end (C
    /// `zgroup_zero_tail()`).
    ///
    /// ```ignore
    /// // C: zgroup_zero_tail(zio, size);
    /// io.zero_from(size)?;
    /// ```
    pub fn zero_from(&self, offset: usize) -> Result {
        let total = self.pages.plain.len() * PAGE_SIZE;
        let len = total.checked_sub(offset).ok_or(EINVAL)?;
        self.span(offset, len, |page, at, _, len| page.zero(at, len))
    }

    /// Prepares the bio of the I/O: for a write on a Soft disk, encrypts the plain pages into
    /// the bounce pages first; then allocates a bio at the sector of page
    /// [`first`](Io::first) of the extent, with the inline key of an Inline disk. Errors leave
    /// nothing to undo. Hold one prepared I/O at a time: the bio comes from a mempool, which
    /// may wait for a free one. May sleep.
    ///
    /// ```ignore
    /// // C: ret = zgroup_prep_io(zio);
    /// let bio = io.prepare(Op::Write)?;
    /// ```
    pub fn prepare(self: &Arc<Self>, op: Op) -> Result<Prepared<'_, T>> {
        if op == Op::Write {
            self.disk.encrypt(&self.pages, self.page_number())?;
        }
        let sector = self.disk.sector(self.eid, self.first);
        let mut bio = Bio::new(&self.disk.bdev, op, sector, self.pages.plain.len())?;
        if self.disk.kind == Kind::Inline {
            bio.crypt()?;
        }
        Ok(Prepared { io: self, bio })
    }

    /// On a Soft disk, decrypts the bounce pages that a read filled into the plain pages; does
    /// nothing otherwise. The caller decides when, after a successful read. May sleep.
    ///
    /// ```ignore
    /// // C: zio->status = zgroup_decrypt_pages(zio);
    /// io.decrypt()?;
    /// ```
    pub fn decrypt(&self) -> Result {
        self.disk.decrypt(&self.pages, self.page_number())
    }

    /// Whether the disk encrypts in software, so that reads need [`decrypt`](Io::decrypt) (C
    /// `zgroup_io_crypt()`).
    pub fn soft(&self) -> bool {
        self.disk.kind == Kind::Soft
    }

    // The logical page number of page `first` of the extent, the IV of a Soft disk.
    fn page_number(&self) -> u64 {
        self.eid as u64 * PAGES as u64 + self.first as u64
    }

    // The pages that the bio writes or reads: the bounce pages of a Soft disk, else the plain
    // pages.
    fn bio_pages(&self) -> &[Page] {
        self.pages.bounce.as_deref().unwrap_or(&self.pages.plain)
    }

    // Calls `each(page, offset in it, offset in the data, length)` for the bytes offset to
    // offset + len of the plain pages; EINVAL past the end.
    fn span(
        &self,
        offset: usize,
        len: usize,
        mut each: impl FnMut(&Page, usize, usize, usize) -> Result,
    ) -> Result {
        let total = self.pages.plain.len() * PAGE_SIZE;
        if offset > total || len > total - offset {
            return Err(EINVAL);
        }
        let mut done = 0;
        while done < len {
            let at = offset + done;
            let part = (len - done).min(PAGE_SIZE - at % PAGE_SIZE);
            each(
                &self.pages.plain[at / PAGE_SIZE],
                at % PAGE_SIZE,
                done,
                part,
            )?;
            done += part;
        }
        Ok(())
    }
}

impl<T: Owner> bio::Io for Io<T> {
    fn pages(&self) -> &[Page] {
        self.bio_pages()
    }

    fn end_io(&self, result: Result) {
        T::end_io(self, result);
    }

    fn done(this: Arc<Self>, result: Result) {
        T::done(this, result);
    }
}

/// An [`Io`] with its bio allocated ([`Io::prepare`]); dropping it frees the bio unsubmitted.
pub struct Prepared<'a, T: Owner> {
    io: &'a Arc<Io<T>>,
    bio: Bio<'a>,
}

impl<T: Owner> Prepared<'_, T> {
    /// Submits the bio and returns: [`Owner::end_io`] runs when it completes, then
    /// [`Owner::done`], with their own reference to the I/O. `EINVAL` and `ENODEV` as
    /// [`Bio::submit`]; then nothing is submitted. May sleep.
    ///
    /// ```ignore
    /// // C: submit_bio(zio->bio);
    /// io.prepare(Op::Write)?.submit()?;
    /// ```
    pub fn submit(self) -> Result {
        self.bio.submit(self.io.clone())
    }

    /// Submits the bio and waits for it, inside the submission of another bio too, as
    /// [`Bio::wait`] does; [`Owner::end_io`] and [`Owner::done`] are not called. May sleep.
    ///
    /// ```ignore
    /// // C: ret = submit_bio_wait(zio->bio);
    /// io.prepare(Op::Read)?.wait()?;
    /// io.decrypt()?;
    /// ```
    pub fn wait(self) -> Result {
        self.bio.wait(self.io.bio_pages())
    }
}

// EINVAL when two ranges share a byte or one ends past the end of the device; ENOMEM.
fn check_layout(bdev: &Bdev, targets: &[Range]) -> Result {
    let end = bdev.nr_bytes();
    let mut sorted = KVVec::with_capacity(targets.len(), GFP_KERNEL)?;
    for target in targets {
        // Callers checked that physical + length does not overflow.
        if target.physical + target.length > end {
            return Err(EINVAL);
        }
        // An empty range maps no extent and shares no byte.
        if target.length != 0 {
            sorted.push(*target, GFP_KERNEL)?;
        }
    }
    sorted.sort_unstable_by_key(|range| range.physical);
    for pair in sorted.windows(2) {
        if pair[0].physical + pair[0].length > pair[1].physical {
            return Err(EINVAL);
        }
    }
    Ok(())
}

// The word and the bit of extent `eid` in the bitmap.
fn bit_of(eid: usize) -> (usize, usize) {
    let bits = usize::BITS as usize;
    (eid / bits, 1 << (eid % bits))
}

// The IV of logical page `page` of a Soft disk: the number, little endian, in 16 bytes.
fn iv_of(page: u64) -> [u8; IV_SIZE] {
    let mut iv = [0u8; IV_SIZE];
    iv[..8].copy_from_slice(&page.to_le_bytes());
    iv
}

// A new xts(aes) handle with a random 64-byte key, cleared once set.
fn soft_key() -> Result<Skcipher> {
    let mut tfm = Skcipher::new(c"xts(aes)")?;
    let mut key = Secret::<64>::new();
    key.fill_random()?;
    let set = tfm.set_key(key.as_bytes());
    key.clear();
    set?;
    Ok(tfm)
}

// Starts the hardware-wrapped AES-256-XTS key of provisioning key `id` on the device.
fn inline_key(bdev: &mut Bdev, id: i32) -> Result {
    let mut raw = Secret::<MAX_KEY_SIZE>::new();
    let started = provisioning_key(id, KeySpec::Identifier, &mut raw).and_then(|()| {
        bdev.start_key(InlineKey {
            raw: raw.as_bytes(),
            kind: KeyType::HwWrapped,
            mode: CryptoMode::Aes256Xts,
            dun_bytes: 8,
            unit: PAGE_SIZE as u32,
        })
    });
    raw.clear();
    started
}

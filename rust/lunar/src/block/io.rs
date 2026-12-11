// SPDX-License-Identifier: GPL-2.0

//! Block devices opened by path, bios with inline encryption, and plugs (android16-6.12,
//! `CONFIG_LUNAR_RUST_LUNAR_BLOCK_IO`).
//!
//! A [`Bdev`] is a block device opened like `filp_open_block()` does, with the credentials,
//! permission and LSM checks of the calling task. It counts every [`Bio`] from its submission
//! to its completion, and dropping it waits for that count to reach zero before it evicts its
//! inline encryption key and closes the device, so no I/O outlives the device or the key it
//! uses. A bio not yet submitted borrows the device.
//!
//! Bios come from a pool of lunar (a mempool, so they never fail to allocate once a device is
//! open) and complete on one of two workqueues of lunar that keep a rescuer thread: reads on a
//! high-priority unbound one, writes on a normal one, as zram writeback needs.
//!
//! ```ignore
//! use lunar::block::io::{Bdev, Bio, Io, Open, Op};
//! use lunar::mm::Page;
//!
//! struct Extent {
//!     pages: KVec<Page>,
//!     done: Completion,
//! }
//!
//! impl Io for Extent {
//!     fn pages(&self) -> &[Page] {
//!         &self.pages
//!     }
//!
//!     // In the completion context: must not sleep.
//!     fn end_io(&self, _result: Result) {
//!         self.done.complete_all();
//!     }
//!
//!     // On the write workqueue of lunar, where it may sleep.
//!     fn done(this: Arc<Self>, result: Result) {
//!         if result.is_err() {
//!             pr_warn!("extent write failed\n");
//!         }
//!     }
//! }
//!
//! let bdev = Bdev::open(module, c"/dev/block/loop7", Open::Exclusive)?;
//! let bio = Bio::new(&bdev, Op::Write, sector, 8)?;
//! bio.submit(extent)?;
//! ```
//!
//! The same in C:
//!
//! ```c
//! file = filp_open_block("/dev/block/loop7", O_RDWR | O_LARGEFILE | O_EXCL, 0);
//! if (IS_ERR(file))
//!         return PTR_ERR(file);
//! bio = bio_alloc(file_bdev(file), 8, REQ_OP_WRITE, GFP_NOIO);
//! bio->bi_iter.bi_sector = sector;
//! for (i = 0; i < 8; i++)
//!         bio_add_page(bio, ext->pages[i], PAGE_SIZE, 0);
//! bio->bi_end_io = ext_end_io;    /* complete_all(), then queue_work() */
//! bio->bi_private = ext;
//! __module_get(THIS_MODULE);      /* put after the work has run */
//! atomic_inc(&nr_io);             /* waited for before bdev_fput() */
//! submit_bio(bio);
//! ```
//!
//! Each submitted bio holds the module given to [`Bdev::open`] until its [`Io::done`] has
//! returned, so the module cannot be unloaded under a callback.

use crate::{
    bindings,
    error::{
        from_err_ptr,
        to_result, //
    },
    mm::{
        Page,
        PAGE_SIZE, //
    },
    prelude::*,
    sync::Arc, //
};
use core::{
    marker::PhantomData,
    mem::{
        align_of,
        size_of,
        ManuallyDrop, //
    },
    ptr::{
        addr_of,
        addr_of_mut,
        NonNull, //
    },
    sync::atomic::{
        AtomicI32,
        AtomicPtr,
        AtomicU32,
        Ordering, //
    }, //
};

/// How [`Bdev::open`] claims the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// Shared with other openers (C `O_RDWR`).
    Shared,
    /// Claimed for this opener alone (C `O_EXCL`): another exclusive opener, such as the
    /// zram `backing_dev`, gets `EBUSY`, and so does this one if the device is already claimed.
    Exclusive,
}

/// The operation of a [`Bio`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `REQ_OP_READ`.
    Read,
    /// `REQ_OP_WRITE`.
    Write,
}

/// The type of an inline encryption key (C `enum blk_crypto_key_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyType {
    /// A key in plain form (`BLK_CRYPTO_KEY_TYPE_STANDARD`).
    Standard,
    /// A key wrapped by the storage hardware (`BLK_CRYPTO_KEY_TYPE_HW_WRAPPED`).
    HwWrapped,
}

impl KeyType {
    /// The type with the C value `raw`, as user space passes it.
    pub fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            bindings::lunar_block_io_LUNAR_BLOCK_IO_KEY_STANDARD => Some(Self::Standard),
            bindings::lunar_block_io_LUNAR_BLOCK_IO_KEY_HW_WRAPPED => Some(Self::HwWrapped),
            _ => None,
        }
    }

    #[cfg_attr(
        not(CONFIG_BLK_INLINE_ENCRYPTION),
        expect(dead_code, reason = "only start_key uses it, with inline encryption")
    )]
    fn raw(self) -> u32 {
        match self {
            Self::Standard => bindings::lunar_block_io_LUNAR_BLOCK_IO_KEY_STANDARD,
            Self::HwWrapped => bindings::lunar_block_io_LUNAR_BLOCK_IO_KEY_HW_WRAPPED,
        }
    }
}

/// The cipher of an inline encryption key (C `enum blk_crypto_mode_num`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoMode {
    /// `BLK_ENCRYPTION_MODE_AES_256_XTS`.
    Aes256Xts,
    /// `BLK_ENCRYPTION_MODE_AES_128_CBC_ESSIV`.
    Aes128CbcEssiv,
    /// `BLK_ENCRYPTION_MODE_ADIANTUM`.
    Adiantum,
    /// `BLK_ENCRYPTION_MODE_SM4_XTS`.
    Sm4Xts,
}

impl CryptoMode {
    /// The mode with the C value `raw`, as user space passes it.
    pub fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_AES_256_XTS => Some(Self::Aes256Xts),
            bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_AES_128_CBC_ESSIV => {
                Some(Self::Aes128CbcEssiv)
            }
            bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_ADIANTUM => Some(Self::Adiantum),
            bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_SM4_XTS => Some(Self::Sm4Xts),
            _ => None,
        }
    }

    #[cfg_attr(
        not(CONFIG_BLK_INLINE_ENCRYPTION),
        expect(dead_code, reason = "only start_key uses it, with inline encryption")
    )]
    fn raw(self) -> u32 {
        match self {
            Self::Aes256Xts => bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_AES_256_XTS,
            Self::Aes128CbcEssiv => bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_AES_128_CBC_ESSIV,
            Self::Adiantum => bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_ADIANTUM,
            Self::Sm4Xts => bindings::lunar_block_io_LUNAR_BLOCK_IO_MODE_SM4_XTS,
        }
    }
}

/// The longest inline encryption key in bytes, a hardware-wrapped one (C
/// `BLK_CRYPTO_MAX_ANY_KEY_SIZE`): the size of a [`Secret`](crate::crypto::Secret) that
/// [`provisioning_key`](crate::crypto::provisioning_key) fills for [`Bdev::start_key`].
pub const MAX_KEY_SIZE: usize = bindings::lunar_block_io_LUNAR_BLOCK_IO_MAX_KEY_SIZE as usize;

/// An inline encryption key for [`Bdev::start_key`] (the arguments of C
/// `blk_crypto_init_key()`).
pub struct InlineKey<'a> {
    /// The key bytes, at most [`MAX_KEY_SIZE`]; the block layer copies them.
    pub raw: &'a [u8],
    /// The type of the key.
    pub kind: KeyType,
    /// The cipher.
    pub mode: CryptoMode,
    /// The bytes of the data unit number that the device uses (8 for UFS).
    pub dun_bytes: u32,
    /// The data unit size in bytes, a power of two (`PAGE_SIZE` for page-sized units).
    pub unit: u32,
}

struct Inner {
    file: NonNull<bindings::file>,
    bdev: NonNull<bindings::block_device>,
    // The module whose Io callbacks the bios of the device call (null when built in).
    module: *mut bindings::module,
    // Set once by start_key and read when a bio is allocated; freed by Bdev::drop after the
    // drain, when no bio can use it any more.
    key: AtomicPtr<c_void>,
    // log2 of the data unit size and the DUN bytes of the key; written before the key is
    // published, read after it is loaded.
    unit_shift: AtomicU32,
    dun_bytes: AtomicU32,
    // Bios from their submission to their completion.
    inflight: AtomicI32,
}

impl Inner {
    fn inflight(&self) -> *mut bindings::atomic_t {
        self.inflight.as_ptr().cast()
    }
}

/// A block device opened by path for reading and writing (C `filp_open_block()`). Dropping it
/// waits for every submitted [`Bio`] of the device to complete, evicts its inline encryption
/// key and closes the device, giving up an exclusive claim at once (C `blk_crypto_evict_key()`,
/// `kfree_sensitive()`, `bdev_fput()`). Drop it in process context, outside the submission of
/// a bio and outside [`Io::end_io`]; [`Io::done`] may drop it.
pub struct Bdev {
    inner: NonNull<Inner>,
}

// SAFETY: the file, the block device and the key are kernel objects without task affinity; the
// handle only moves a pointer to them.
unsafe impl Send for Bdev {}

// SAFETY: the shared operations (allocating bios, reading the size and number) are
// synchronized by the kernel or by the atomics of Inner; start_key needs `&mut self`.
unsafe impl Sync for Bdev {}

impl Bdev {
    /// Opens the block device at `path` for reading and writing, with the credentials,
    /// permission and LSM checks of the calling task: `ENOTBLK` when the path is not a block
    /// device, `EBUSY` when an exclusive claim is in the way, `EPERM` from a kernel thread (a
    /// workqueue, [`Io::done`]), which would open it as the kernel. `module` is the module of
    /// the [`Io`] owners of the device's bios: each submitted bio holds it until its
    /// [`Io::done`] has returned. So only that module submits to the device, with `Io` types
    /// of its own. May sleep.
    ///
    /// ```ignore
    /// // C: file = filp_open_block(path, O_RDWR | O_LARGEFILE | O_EXCL, 0);
    /// let bdev = Bdev::open(module, path, Open::Exclusive)?;
    /// ```
    pub fn open(module: &'static ThisModule, path: &CStr, open: Open) -> Result<Self> {
        // SAFETY: may sleep, as this function may; the pool is set up once and never freed.
        to_result(unsafe { bindings::bio_setup(FRONT_PAD as u32) })?;
        // SAFETY: path is NUL-terminated; the helper returns a file reference or an ERR_PTR.
        let file = from_err_ptr(unsafe {
            bindings::bdev_open(path.as_ptr().cast(), open == Open::Exclusive)
        })?;
        let file = NonNull::new(file).ok_or(ENOTBLK)?;
        // SAFETY: the file is a block device file (filp_open_block checked it) that we hold.
        let Some(bdev) = NonNull::new(unsafe { bindings::file_bdev(file.as_ptr()) }) else {
            // SAFETY: we own the file reference and nothing else uses it.
            unsafe { bindings::bdev_close(file.as_ptr()) };
            return Err(ENOTBLK);
        };
        let inner = KBox::new(
            Inner {
                file,
                bdev,
                module: module.as_ptr(),
                key: AtomicPtr::new(core::ptr::null_mut()),
                unit_shift: AtomicU32::new(0),
                dun_bytes: AtomicU32::new(0),
                inflight: AtomicI32::new(0),
            },
            GFP_KERNEL,
        );
        match inner {
            Ok(inner) => Ok(Self {
                // SAFETY: KBox::into_raw never returns null.
                inner: unsafe { NonNull::new_unchecked(KBox::into_raw(inner)) },
            }),
            Err(error) => {
                // SAFETY: we own the file reference and nothing else uses it.
                unsafe { bindings::bdev_close(file.as_ptr()) };
                Err(error.into())
            }
        }
    }

    fn inner(&self) -> &Inner {
        // SAFETY: the allocation lives until Drop, which needs `&mut self`.
        unsafe { self.inner.as_ref() }
    }

    /// Starts using an inline encryption key on the device (C `blk_crypto_init_key()` and
    /// `blk_crypto_start_using_key()`). Bios allocated after this can use it with
    /// [`Bio::crypt`]. A device holds one key: a second call fails with `EBUSY`. `EINVAL` for a
    /// data unit that is not a power of two from 512 bytes to `PAGE_SIZE` (bios hold whole
    /// pages, which the block layer checks unit by unit), or that the block layer refuses. Fails with `EOPNOTSUPP` without `CONFIG_BLK_INLINE_ENCRYPTION`, and with the
    /// error of the block layer when neither the device nor the crypto fallback supports the
    /// key (the fallback takes no hardware-wrapped key). May sleep.
    ///
    /// ```ignore
    /// // C: blk_crypto_init_key(key, raw, size, BLK_CRYPTO_KEY_TYPE_HW_WRAPPED,
    /// //                        BLK_ENCRYPTION_MODE_AES_256_XTS, 8, PAGE_SIZE);
    /// //    blk_crypto_start_using_key(bdev, key);
    /// bdev.start_key(InlineKey {
    ///     raw: secret.as_bytes(),
    ///     kind: KeyType::HwWrapped,
    ///     mode: CryptoMode::Aes256Xts,
    ///     dun_bytes: 8,
    ///     unit: PAGE_SIZE as u32,
    /// })?;
    /// secret.clear();
    /// ```
    pub fn start_key(&mut self, key: InlineKey<'_>) -> Result {
        #[cfg(CONFIG_BLK_INLINE_ENCRYPTION)]
        {
            let inner = self.inner();
            if !inner.key.load(Ordering::Acquire).is_null() {
                return Err(EBUSY);
            }
            if !key.unit.is_power_of_two() || key.unit < SECTOR_SIZE || key.unit > PAGE_SIZE as u32
            {
                return Err(EINVAL);
            }
            // SAFETY: the device is open and raw is readable for its length; the helper copies
            // the key and returns a key that it owns or an ERR_PTR, after zeroing its copy.
            let started = from_err_ptr(unsafe {
                bindings::crypto_key_start(
                    inner.bdev.as_ptr(),
                    key.raw.as_ptr(),
                    key.raw.len(),
                    key.kind.raw(),
                    key.mode.raw(),
                    key.dun_bytes,
                    key.unit,
                )
            })?;
            inner
                .unit_shift
                .store(key.unit.trailing_zeros(), Ordering::Relaxed);
            inner.dun_bytes.store(key.dun_bytes, Ordering::Relaxed);
            if inner
                .key
                .compare_exchange(
                    core::ptr::null_mut(),
                    started,
                    Ordering::Release,
                    Ordering::Relaxed,
                )
                .is_err()
            {
                // SAFETY: the key is ours alone and no bio has used it.
                unsafe { bindings::crypto_key_stop(inner.bdev.as_ptr(), started) };
                return Err(EBUSY);
            }
            Ok(())
        }
        #[cfg(not(CONFIG_BLK_INLINE_ENCRYPTION))]
        {
            let _ = key;
            Err(Error::from_errno(-(bindings::EOPNOTSUPP as i32)))
        }
    }

    /// The size of the device in bytes (C `bdev_nr_bytes()`).
    pub fn nr_bytes(&self) -> u64 {
        // SAFETY: the device stays open while the borrow lasts.
        unsafe { bindings::bdev_nr_bytes(self.inner().bdev.as_ptr()) }
    }

    /// The major number of the device (C `MAJOR(bdev->bd_dev)`).
    pub fn major(&self) -> u32 {
        self.dev() >> MINOR_BITS
    }

    /// The minor number of the device (C `MINOR(bdev->bd_dev)`).
    pub fn minor(&self) -> u32 {
        self.dev() & ((1 << MINOR_BITS) - 1)
    }

    fn dev(&self) -> u32 {
        // SAFETY: bd_dev is set when the block device is created and never changes.
        unsafe { (*self.inner().bdev.as_ptr()).bd_dev }
    }
}

// include/linux/kdev_t.h: MINORBITS.
const MINOR_BITS: u32 = 20;
// include/linux/blk_types.h: SECTOR_SHIFT.
const SECTOR_SHIFT: u32 = 9;
const SECTOR_SIZE: u32 = 1 << SECTOR_SHIFT;

impl Drop for Bdev {
    fn drop(&mut self) {
        let inner = self.inner();
        // SAFETY: the count and the device live until the end of this function; the drain
        // returns once every submitted bio of the device has completed, after which no bio
        // uses the device or the key.
        unsafe { bindings::bio_drain(inner.inflight(), inner.bdev.as_ptr()) };
        let key = inner.key.swap(core::ptr::null_mut(), Ordering::Acquire);
        if !key.is_null() {
            // SAFETY: no bio is left that could use the key, and the device is still open.
            #[cfg(CONFIG_BLK_INLINE_ENCRYPTION)]
            unsafe {
                bindings::crypto_key_stop(inner.bdev.as_ptr(), key)
            };
        }
        let file = inner.file.as_ptr();
        // SAFETY: nothing else refers to the allocation or the file any more.
        unsafe {
            drop(KBox::from_raw(self.inner.as_ptr()));
            bindings::bdev_close(file);
        }
    }
}

/// The owner of an asynchronous [`Bio`]: it holds the pages, which must stay until the I/O
/// ends, and hears about the end.
pub trait Io: Send + Sync + 'static {
    /// The pages of the bio, in order. [`Bio::submit`] calls it once.
    fn pages(&self) -> &[Page];

    /// Called when the bio completes: in interrupt context, in a block driver's thread or
    /// workqueue (the crypto fallback decrypts reads on one), or in the submitting task, inside
    /// [`Bio::submit`] or when a plug sends its bios ([`with_plug`] returning, or sleeping
    /// inside it), if the bio fails before it reaches the device. So it must not sleep, nor
    /// take a lock that the submitter holds across `submit` or the plug: for example, it wakes
    /// a waiter. Then [`Io::done`] follows on a workqueue.
    fn end_io(&self, _result: Result) {}

    /// Called once the bio has completed, on the read or the write workqueue of lunar, where it
    /// may sleep. The bio no longer counts on its device, which may already be closed, and may
    /// drop the device; the pages can be reused. It must not wait for the `done` of another
    /// bio: under memory pressure one rescuer thread runs them in turn.
    fn done(this: Arc<Self>, result: Result);
}

/// A bio of a [`Bdev`], allocated but not yet submitted (C `bio_alloc()`). It borrows the
/// device, so the device cannot be dropped or given a key while the bio waits to be
/// submitted. Dropping it unsubmitted frees it.
pub struct Bio<'a> {
    bio: NonNull<bindings::bio>,
    inner: NonNull<Inner>,
    key: *mut c_void,
    sector: u64,
    nr: usize,
    crypt: bool,
    _bdev: PhantomData<&'a Bdev>,
}

// SAFETY: an unsubmitted bio belongs to its owner alone and has no task affinity; the device
// that it borrows is Sync.
unsafe impl Send for Bio<'_> {}

impl<'a> Bio<'a> {
    /// Allocates a bio for `nr_pages` pages (1 to 256) at `sector` (512-byte units) of the
    /// device. Allocate, fill and submit bios one at a time: under memory pressure the pool
    /// waits for a free bio, so holding several unsubmitted ones can wait forever. May sleep.
    ///
    /// ```ignore
    /// // C: bio = bio_alloc(bdev, 8, REQ_OP_READ, GFP_NOIO);
    /// //    bio->bi_iter.bi_sector = sector;
    /// let bio = Bio::new(&bdev, Op::Read, sector, 8)?;
    /// ```
    pub fn new(bdev: &'a Bdev, op: Op, sector: u64, nr_pages: usize) -> Result<Self> {
        let nr = u16::try_from(nr_pages).map_err(|_| EINVAL)?;
        if nr == 0 || u32::from(nr) > bindings::lunar_block_io_LUNAR_BLOCK_IO_MAX_VECS {
            return Err(EINVAL);
        }
        let inner = bdev.inner();
        // SAFETY: the device is open; Bdev::open set the pool up, so this does not fail.
        let bio = unsafe { bindings::bio_alloc(inner.bdev.as_ptr(), nr, op == Op::Write) };
        let bio = NonNull::new(bio).ok_or(ENOMEM)?;
        // SAFETY: the bio is ours; its front pad is FRONT_PAD bytes of our Front, uninitialized.
        unsafe {
            addr_of_mut!((*bio.as_ptr()).bi_iter.bi_sector).write(sector);
            let front = front_of(bio.as_ptr());
            addr_of_mut!((*front).write).write(op == Op::Write);
        }
        Ok(Self {
            bio,
            inner: bdev.inner,
            key: inner.key.load(Ordering::Acquire),
            sector,
            nr: nr_pages,
            crypt: false,
            _bdev: PhantomData,
        })
    }

    /// Encrypts or decrypts the bio inline with the key of the device (C
    /// `bio_crypt_set_ctx()`). The data unit number comes from the sector, so that every data
    /// unit of the device has its own: `sector * 512 / unit`. `EINVAL` when the device had no
    /// key when the bio was allocated, when the bio already has one, when the sector is not at
    /// the start of a data unit, or when the last data unit number of the bio does not fit the
    /// DUN bytes of the key. May sleep.
    ///
    /// ```ignore
    /// // C: u64 dun[BLK_CRYPTO_DUN_ARRAY_SIZE] = { sector >> (ilog2(unit) - SECTOR_SHIFT) };
    /// //    bio_crypt_set_ctx(bio, key, dun, GFP_NOIO);
    /// bio.crypt()?;
    /// ```
    pub fn crypt(&mut self) -> Result {
        if self.key.is_null() || self.crypt {
            return Err(EINVAL);
        }
        // SAFETY: the device is borrowed; the fields were written before the key that this bio
        // loaded with Acquire was published.
        let (shift, dun_bytes) = unsafe {
            let inner = self.inner.as_ref();
            (
                inner.unit_shift.load(Ordering::Relaxed) - SECTOR_SHIFT,
                inner.dun_bytes.load(Ordering::Relaxed),
            )
        };
        if self.sector & ((1u64 << shift) - 1) != 0 {
            return Err(EINVAL);
        }
        let dun = self.sector >> shift;
        let units = ((self.nr * PAGE_SIZE) as u64) >> (shift + SECTOR_SHIFT);
        let last = dun.checked_add(units - 1).ok_or(EINVAL)?;
        if dun_bytes < 8 && last >> (8 * dun_bytes) != 0 {
            return Err(EINVAL);
        }
        #[cfg(CONFIG_BLK_INLINE_ENCRYPTION)]
        // SAFETY: the bio is ours and the key outlives it (Bdev::drop drains bios first).
        unsafe {
            bindings::bio_crypt(self.bio.as_ptr(), self.key, dun)
        };
        self.crypt = true;
        Ok(())
    }

    fn add(&self, pages: &[Page]) -> Result {
        if pages.is_empty() || pages.len() > self.nr {
            return Err(EINVAL);
        }
        for page in pages {
            // SAFETY: the bio has room for nr pages, so the whole page is added.
            let added = unsafe {
                bindings::bio_add_page(self.bio.as_ptr(), page.as_ptr(), PAGE_SIZE as u32, 0)
            };
            if added != PAGE_SIZE as i32 {
                return Err(EIO);
            }
        }
        Ok(())
    }

    fn into_parts(self) -> (*mut bindings::bio, NonNull<Inner>) {
        let this = ManuallyDrop::new(self);
        (this.bio.as_ptr(), this.inner)
    }

    /// Submits the bio with `pages` (at most the number given to [`Bio::new`]) and waits for
    /// it (C `submit_bio_wait()`). Inside the submission of another bio, as in a stacked block
    /// driver, it submits and waits on the read workqueue of lunar instead, where the bio can
    /// make progress. May sleep.
    ///
    /// ```ignore
    /// // C: bio_add_page(bio, page, PAGE_SIZE, 0) for each page;
    /// //    ret = submit_bio_wait(bio);
    /// //    bio_put(bio);
    /// Bio::new(&bdev, Op::Read, sector, 1)?.wait(&pages)?;
    /// ```
    pub fn wait(self, pages: &[Page]) -> Result {
        self.add(pages)?;
        let (bio, inner) = self.into_parts();
        // SAFETY: the device is borrowed for 'a, which outlives this call.
        let inner = unsafe { inner.as_ref() };
        inner.inflight.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the bio is complete and ours; the pages stay borrowed until it ends.
        let ret = unsafe { bindings::bio_submit_wait(bio) };
        // SAFETY: the bio has ended; the count was raised above.
        unsafe {
            bindings::bio_put(bio);
            bindings::bio_io_put(inner.inflight());
        }
        to_result(ret)
    }

    /// Submits the bio with the pages of `io` (at most the number given to [`Bio::new`]) and
    /// returns. When the bio completes, [`Io::end_io`] runs in the completion context, then
    /// [`Io::done`] on the read or the write workqueue of lunar. `EINVAL` for a wrong number of
    /// pages and `ENODEV` while the module of the device is being unloaded; then nothing is
    /// submitted and `io` is dropped here. May sleep.
    ///
    /// ```ignore
    /// // C: bio_add_page() for each page; bio->bi_end_io = ...; submit_bio(bio);
    /// bio.submit(extent)?;
    /// ```
    pub fn submit<T: Io>(self, io: Arc<T>) -> Result {
        self.add(io.pages())?;
        // SAFETY: the device is borrowed; module is its module or null.
        let module = unsafe { self.inner.as_ref().module };
        // SAFETY: the module is live: the caller runs in it or holds it through the device.
        if !unsafe { bindings::try_module_get(module) } {
            return Err(ENODEV);
        }
        let (bio, inner) = self.into_parts();
        // SAFETY: the device is borrowed for 'a, which outlives this call; the count keeps it
        // open until bio_end_io.
        unsafe { inner.as_ref() }
            .inflight
            .fetch_add(1, Ordering::Relaxed);
        // SAFETY: the bio is complete and ours, its front pad holds our Front; io stays alive in
        // the Front (as a raw Arc) until bio_work hands it to T::done.
        unsafe {
            let front = front_of(bio);
            addr_of_mut!((*front).inner).write(inner.as_ptr());
            addr_of_mut!((*front).module).write(module);
            addr_of_mut!((*front).owner).write(Arc::into_raw(io).cast());
            addr_of_mut!((*front).end_io).write(end_io_of::<T>);
            addr_of_mut!((*front).done).write(done_of::<T>);
            (*bio).bi_end_io = Some(bio_end_io);
            bindings::submit_bio(bio);
        }
        Ok(())
    }
}

impl Drop for Bio<'_> {
    fn drop(&mut self) {
        // SAFETY: the bio was never submitted.
        unsafe { bindings::bio_put(self.bio.as_ptr()) };
    }
}

// What lunar keeps in front of each bio of its pool, from Bio::new to the end of bio_work.
#[repr(C)]
struct Front {
    // First: bio_work gets the Front from the work.
    work: bindings::work_struct,
    // Valid until bio_end_io drops the bio from the count.
    inner: *const Inner,
    module: *mut bindings::module,
    owner: *const c_void,
    end_io: unsafe fn(*const c_void, Result),
    done: unsafe fn(*const c_void, Result),
    status: i32,
    write: bool,
}

const FRONT_PAD: usize =
    (size_of::<Front>() + align_of::<bindings::bio>() - 1) & !(align_of::<bindings::bio>() - 1);

/// # Safety
/// `bio` comes from the lunar pool, whose front pad is FRONT_PAD bytes.
unsafe fn front_of(bio: *mut bindings::bio) -> *mut Front {
    // SAFETY: the pool puts FRONT_PAD bytes in front of every bio, aligned for a bio.
    unsafe { bio.cast::<u8>().sub(FRONT_PAD).cast() }
}

/// # Safety
/// `owner` comes from `Arc::<T>::into_raw` and is still owned by the Front.
unsafe fn end_io_of<T: Io>(owner: *const c_void, result: Result) {
    // SAFETY: the Front holds the reference until bio_work.
    let io = unsafe { &*owner.cast::<T>() };
    io.end_io(result);
}

/// # Safety
/// `owner` comes from `Arc::<T>::into_raw`; the reference moves to `T::done`.
unsafe fn done_of<T: Io>(owner: *const c_void, result: Result) {
    // SAFETY: the reference that submit leaked is taken back exactly once, here.
    let io = unsafe { Arc::from_raw(owner.cast::<T>()) };
    T::done(io, result);
}

/// # Safety
/// Called by the block layer, once, for a bio that [`Bio::submit`] submitted.
unsafe extern "C" fn bio_end_io(bio: *mut bindings::bio) {
    // SAFETY: the bio is ours until bio_defer hands it to bio_work, which may free it at once,
    // so nothing reads the Front after that call. The count keeps inner alive until
    // bio_io_put, its last use: the work is queued by then, so a drain followed by flush()
    // waits for it.
    unsafe {
        let front = front_of(bio);
        let status = bindings::blk_status_to_errno((*bio).bi_status);
        addr_of_mut!((*front).status).write(status);
        ((*front).end_io)((*front).owner, to_result(status));
        let inflight = (*(*front).inner).inflight();
        bindings::bio_defer(addr_of_mut!((*front).work), Some(bio_work), (*front).write);
        bindings::bio_io_put(inflight);
    }
}

/// # Safety
/// Queued once by bio_end_io, with the work of a Front.
unsafe extern "C" fn bio_work(work: *mut bindings::work_struct) {
    let front = work.cast::<Front>();
    // SAFETY: the Front stays until bio_put below; everything needed later is copied first.
    let (module, owner, done, status) = unsafe {
        (
            addr_of!((*front).module).read(),
            addr_of!((*front).owner).read(),
            addr_of!((*front).done).read(),
            addr_of!((*front).status).read(),
        )
    };
    // SAFETY: the bio is put first, so that its pool element is free again for a bio that
    // done allocates; putting it after the device closed only releases the pool element, the
    // crypt context and the cgroup reference. Then the owner takes its reference back. The
    // module reference that submit took is dropped last, here in built-in code.
    unsafe {
        bindings::bio_put(front.cast::<u8>().add(FRONT_PAD).cast());
        done(owner, to_result(status));
        bindings::module_put(module);
    }
}

/// Waits until every [`Io::done`] queued so far has returned (C `flush_workqueue()` on both
/// workqueues of lunar). Once a [`Bdev`] has been dropped, every `done` of its bios is
/// queued, so this waits for all of them. A module needs it only on an error path of its init
/// after submitting bios, after dropping its devices: the kernel frees a module whose init
/// failed even while bios hold it. Must not be called from [`Io::done`]. May sleep.
///
/// ```ignore
/// // C: flush_workqueue(my_end_io_wq);
/// lunar::block::io::flush();
/// ```
pub fn flush() {
    // SAFETY: may sleep, as this function may; does nothing before the first device opens.
    unsafe { bindings::bio_flush() };
}

/// Runs `run` with the bios that it submits held back and sent to the device together when it
/// returns (C `blk_start_plug()` and `blk_finish_plug()`). Inside another plug, the outer plug
/// holds them instead. `run` may sleep; sleeping sends the held bios early, as in C.
///
/// ```ignore
/// // C: blk_start_plug(&plug);
/// //    ... submit_bio() ...
/// //    blk_finish_plug(&plug);
/// lunar::block::io::with_plug(|| {
///     first.submit(a)?;
///     second.submit(b)
/// })?;
/// ```
pub fn with_plug<R>(run: impl FnOnce() -> R) -> R {
    let mut plug = core::mem::MaybeUninit::<bindings::blk_plug>::uninit();
    // SAFETY: the plug stays in this frame until blk_finish_plug, which unlinks it from the
    // task; panics abort the kernel, so the frame cannot be left without finishing it.
    unsafe { bindings::blk_start_plug(plug.as_mut_ptr()) };
    let result = run();
    // SAFETY: started above, in this task.
    unsafe { bindings::blk_finish_plug(plug.as_mut_ptr()) };
    result
}

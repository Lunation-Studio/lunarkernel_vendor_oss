// SPDX-License-Identifier: GPL-2.0

//! The per-open state of a miscdevice declared with `file:`, its reads, and the SIGIO
//! listeners of a device declared with `fasync:`.

use crate::{
    bindings,
    c_owned::{
        ClassKey,
        Mutex, //
    },
    ffi::{
        c_char,
        c_int, //
    }, //
};
use core::cell::UnsafeCell;
use kernel::{
    prelude::*,
    types::Opaque, //
};

/// The state of one open file of a device declared with `file: T` in
/// [`miscdevice!`](crate::miscdevice!).
///
/// Open creates the state, the last close drops it. Each operation runs with the file's own
/// mutex held, taken with C `mutex_lock_interruptible()`: a signal while waiting fails it with
/// `EINTR`. A `read` of zero bytes returns 0 without calling [`read`](Self::read).
///
/// ```ignore
/// // C: static int open(...) { file->private_data = kzalloc(...); ... return stream_open(...); }
/// struct Reader { offset: i64 }
///
/// impl lunar::miscdevice::File for Reader {
///     const STREAM: bool = true;
///
///     fn open() -> Result<Self> {
///         Ok(Self { offset: 0 })
///     }
///
///     fn read(&mut self, out: &mut lunar::miscdevice::ReadBuf<'_>) -> Result<usize> {
///         out.copy(&mut self.offset, b"text\n")
///     }
/// }
/// ```
pub trait File: Sized + Send + 'static {
    /// Opens the file as a stream (C `stream_open()`): it has no position, and neither seeks
    /// nor `pread(2)` work on it.
    const STREAM: bool = false;

    /// Creates the state of a file being opened; an error fails the open.
    fn open() -> Result<Self>;

    /// Reads into `out`, returning the bytes copied. Defaults to `EINVAL`.
    fn read(&mut self, out: &mut ReadBuf<'_>) -> Result<usize> {
        let _ = out;
        Err(EINVAL)
    }
}

/// The user buffer of a read, as [`File::read`] gets it.
pub struct ReadBuf<'a> {
    buf: *mut c_char,
    len: usize,
    _file: core::marker::PhantomData<&'a ()>,
}

impl ReadBuf<'_> {
    /// Copies `data` from `*offset` on into the buffer, at most its length, and advances
    /// `*offset` by the bytes copied (C `simple_read_from_buffer()`). Returns the bytes copied:
    /// 0 at or past the end, `EINVAL` for a negative offset, and `EFAULT` when not a byte
    /// could be copied; a partial fault copies, counts and returns what it could.
    pub fn copy(&mut self, offset: &mut i64, data: &[u8]) -> Result<usize> {
        // SAFETY: data is readable for its length; the helper checks the user range and copies
        // at most len bytes from data[*offset..].
        let ret = unsafe {
            bindings::simple_read_from_buffer(
                self.buf.cast(),
                self.len,
                offset,
                data.as_ptr().cast(),
                data.len(),
            )
        };
        usize::try_from(ret).map_err(|_| Error::from_errno(ret as c_int))
    }
}

/// The SIGIO listeners of a miscdevice (C `struct fasync_struct *`), for its `fasync:` key; a
/// static.
///
/// ```ignore
/// static ASYNC: Fasync = Fasync::new();
///
/// lunar::miscdevice! {
///     DEVICE {
///         name: demo,
///         file: Reader,
///         fasync: ASYNC,
///     },
/// }
///
/// ASYNC.notify_input(); // C: kill_fasync(&async, SIGIO, POLL_IN);
/// ```
pub struct Fasync(UnsafeCell<*mut bindings::fasync_struct>);

// SAFETY: C changes the list under its own fasync_lock and reads it under RCU; Rust code never
// touches the head.
unsafe impl Sync for Fasync {}

impl Fasync {
    /// An empty list.
    pub const fn new() -> Self {
        Self(UnsafeCell::new(core::ptr::null_mut()))
    }

    /// Sends SIGIO with band `POLL_IN` (data to read) to every listener (C
    /// `kill_fasync(&list, SIGIO, POLL_IN)`). Any context but NMI.
    pub fn notify_input(&self) {
        // SAFETY: the head is a valid list, which kill_fasync() reads under RCU.
        unsafe {
            bindings::kill_fasync(
                self.0.get(),
                bindings::SIGIO as c_int,
                bindings::POLL_IN as c_int,
            )
        };
    }

    /// The device's `fasync` operation (C `fasync_helper(fd, file, on, &list)`).
    ///
    /// # Safety
    /// `file` is a live open file of the device that this list belongs to.
    #[doc(hidden)]
    pub unsafe fn __change(&self, fd: c_int, file: *mut bindings::file, on: c_int) -> c_int {
        // SAFETY: the caller passes a live file; fasync_helper() locks the list itself.
        unsafe { bindings::fasync_helper(fd, file, on, self.0.get()) }
    }
}

impl Default for Fasync {
    fn default() -> Self {
        Self::new()
    }
}

/// The boxed state of an open file and the mutex that serializes it.
struct Opened<T> {
    lock: Opaque<bindings::mutex>,
    state: UnsafeCell<T>,
}

/// The `open` of a device declared with `file: T`.
///
/// # Safety
/// `inode` and `file` are the live arguments of the VFS open, and `file->private_data` is free.
#[doc(hidden)]
pub unsafe fn __file_open<T: File>(
    inode: *mut bindings::inode,
    file: *mut bindings::file,
    key: impl ClassKey,
) -> c_int {
    let open = || -> Result<c_int> {
        let opened = KBox::new(
            Opened {
                lock: Opaque::uninit(),
                state: UnsafeCell::new(T::open()?),
            },
            GFP_KERNEL,
        )?;
        // SAFETY: the box keeps the mutex at its address, and nobody else can reach it yet.
        unsafe { Mutex::from_raw(opened.lock.get()).init(c"&opened->lock", key) };
        // SAFETY: the file is being opened; release takes the box back.
        unsafe { (*file).private_data = KBox::into_raw(opened).cast() };
        Ok(if T::STREAM {
            // SAFETY: the live file and inode of this open; stream_open() only changes f_mode.
            unsafe { bindings::stream_open(inode, file) }
        } else {
            0
        })
    };
    open().unwrap_or_else(|error| error.to_errno())
}

/// The `release` of a device declared with `file: T`.
///
/// # Safety
/// `file` is a file of the device that the VFS releases, after its last operation.
#[doc(hidden)]
pub unsafe fn __file_release<T: File>(file: *mut bindings::file) {
    // SAFETY: a successful open stored this box, and no operation runs any more.
    drop(unsafe { KBox::from_raw((*file).private_data.cast::<Opened<T>>()) });
}

/// The `read` of a device declared with `file: T`.
///
/// # Safety
/// `file` is a live file of the device that open gave its state; `buf` is a user address.
#[doc(hidden)]
pub unsafe fn __file_read<T: File>(
    file: *mut bindings::file,
    buf: *mut c_char,
    len: usize,
    pos: *mut bindings::loff_t,
) -> isize {
    let _ = pos;
    if len == 0 {
        return 0;
    }
    // SAFETY: open stored the box, which lives until release, after the last read.
    let opened = unsafe { &*(*file).private_data.cast::<Opened<T>>() };
    let lock = opened.lock.get();
    // SAFETY: open initialized the mutex.
    #[cfg(not(CONFIG_DEBUG_LOCK_ALLOC))]
    let ret = unsafe { bindings::mutex_lock_interruptible(lock) };
    // SAFETY: as above.
    #[cfg(CONFIG_DEBUG_LOCK_ALLOC)]
    let ret = unsafe { bindings::mutex_lock_interruptible_nested(lock, 0) };
    if ret != 0 {
        return ret as isize;
    }
    let mut out = ReadBuf {
        buf,
        len,
        _file: core::marker::PhantomData,
    };
    // SAFETY: the mutex is held, so this is the only borrow of the state.
    let read = unsafe { &mut *opened.state.get() }.read(&mut out);
    // SAFETY: this task took the mutex above.
    unsafe { bindings::mutex_unlock(lock) };
    match read {
        Ok(copied) => copied as isize,
        Err(error) => error.to_errno() as isize,
    }
}

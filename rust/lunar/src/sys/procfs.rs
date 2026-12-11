// SPDX-License-Identifier: GPL-2.0

//! Owned proc directories, files and callback data.
//!
//! A [`Dir`] or [`Root`] owns every entry it creates. Children are removed in reverse order,
//! before the directory itself. Removal drains callbacks before their data and operations table
//! are freed. Registration and destruction require process context, without callback locks held.

use crate::bindings;
use crate::ffi::{
    c_char,
    c_int,
    c_void, //
};
use core::ffi::CStr;
use core::ptr;
use kernel::{
    alloc::{
        KVVec,
        KVec, //
    },
    prelude::*,
    sync::Arc,
    uaccess::UserSlice, //
};

pub use kernel::seq_file::SeqFile;
pub use kernel::seq_print;

/// Selects the file's read and seek semantics at registration time.
#[derive(Copy, Clone)]
pub enum ReadMode {
    /// `single_open`, `seq_read_iter`, `seq_lseek`, `single_release`.
    ///
    /// `read(2)` behaves as with `seq_read`, which only wraps `seq_read_iter`; `splice(2)` and
    /// `sendfile(2)` also work, as with C's `proc_create_single`, unless [`ProcFile::SPLICE`] is
    /// false.
    Show,
    /// Generate a whole bounded buffer on every read, then serve it from `*ppos` with
    /// `simple_read_from_buffer` (a partial user fault returns the bytes copied and advances
    /// `*ppos` by them); use `default_llseek`.
    Whole,
    /// Take one snapshot per open, then serve it until the file is closed.
    ///
    /// Open calls [`ProcFile::read`] on a zeroed buffer of [`ProcFile::READ_MAX`] bytes from
    /// `kvmalloc` (`ENOMEM` if that fails, `EINVAL` if `read` returns more than the buffer). Every
    /// read serves the whole buffer, whatever length `read` returned, so the file is always
    /// `READ_MAX` bytes long; `stat` reports that size (`proc_set_size`) and `default_llseek`
    /// seeks in it. Release frees the snapshot. As C with `simple_read_from_buffer` over a
    /// `kvzalloc` buffer that its `proc_open` filled.
    Snapshot,
}

/// A copied, NUL-terminated proc write. The trailing zero is outside [`Self::data`].
pub struct WriteData<'a>(&'a [u8]);

impl WriteData<'_> {
    /// Original bytes, including any user-supplied embedded zeros, without the appended zero.
    pub fn data(&self) -> &[u8] {
        &self.0[..self.0.len() - 1]
    }

    /// C-string view, ending at the first embedded zero or the appended terminator.
    pub fn data_cstr(&self) -> &CStr {
        let end = self
            .0
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.0.len() - 1);
        // SAFETY: this subslice ends at its first NUL and contains no earlier NUL.
        unsafe { CStr::from_bytes_with_nul_unchecked(&self.0[..=end]) }
    }
}

/// Behaviour of a proc file. Callback data is shared across CPUs and must be `Sync`.
///
/// Modules retain an `Arc<T>` when they also need access to the state. Registration accepts
/// either another `Arc<T>` or a static reference. A callback must not remove its own directory.
pub trait ProcFile: Sync + 'static {
    /// Selects read/seek operations. Defaults to a seq file.
    const READ_MODE: ReadMode = ReadMode::Show;
    /// Whole-read buffer bound for [`ReadMode::Whole`]; the snapshot size for
    /// [`ReadMode::Snapshot`].
    const READ_MAX: usize = 4096;
    /// Maximum copied write length, at most 256. Zero omits `proc_write` altogether.
    const WRITE_MAX: usize = 0;
    /// Copy at most WRITE_MAX before reporting an overlong write, preserving C EFAULT priority.
    const COPY_BEFORE_LIMIT: bool = false;

    /// Copy one byte regardless of count, substituting zero if it is inaccessible.
    const FIRST_BYTE_WRITE: bool = false;

    /// Advance the file position by the bytes that a write accepted, as a C `proc_write` that
    /// ends with `*ppos += len; return len;`.
    const WRITE_SEEKS: bool = false;

    /// Whether `splice(2)` and `sendfile(2)` read a [`ReadMode::Show`] file. False installs
    /// `seq_read` as `proc_read` instead of `seq_read_iter` as `proc_read_iter`, as a C
    /// `proc_ops` with `.proc_read = seq_read`: only `read(2)` works, and those calls fail with
    /// `EINVAL`.
    const SPLICE: bool = true;

    /// Optionally selects how many prefix bytes to copy from a write. The returned length
    /// is capped at both the original count and WRITE_MAX. An error precedes any user copy.
    fn write_prefix_len(&self, _: usize) -> Option<Result<usize>> {
        None
    }

    /// Handles a prefix write with its original count.
    fn write_prefix(&self, _: &[u8], _: usize) -> Result<usize> {
        Err(EINVAL)
    }

    /// Renders a seq file. Called only in [`ReadMode::Show`].
    fn show(&self, _seq: &SeqFile) -> Result {
        Err(EINVAL)
    }

    /// Generates the whole file into `buf`, returning its initialized length.
    ///
    /// Called for every read in [`ReadMode::Whole`], and once per open in
    /// [`ReadMode::Snapshot`].
    fn read(&self, _buf: &mut [u8]) -> Result<usize> {
        Err(EINVAL)
    }

    /// Handles copied write bytes, without the appended NUL.
    fn write(&self, _data: &[u8]) -> Result<usize> {
        Err(EINVAL)
    }

    /// Handles a first-byte write; procfs returns the original count.
    fn write_first_byte(&self, _byte: u8) {}

    /// Optional C-parser entry point; defaults to [`Self::write`].
    ///
    /// Override this to use [`WriteData::data_cstr`] without copying or looking past a slice.
    fn write_data(&self, data: WriteData<'_>) -> Result<usize> {
        self.write(data.data())
    }

    /// Error for an overlong write; may log before returning. Defaults to `EINVAL`.
    fn too_long(&self, _count: usize) -> Error {
        EINVAL
    }
}

/// Callback storage held until the file has been removed and its callbacks drained.
pub struct Data<T: ProcFile> {
    storage: Storage<T>,
}

enum Storage<T: ProcFile> {
    /// Shared owned callback state.
    Shared(Arc<T>),
    /// State with permanent storage.
    Static(&'static T),
}

impl<T: ProcFile + Send> From<Arc<T>> for Data<T> {
    fn from(data: Arc<T>) -> Self {
        Self {
            storage: Storage::Shared(data),
        }
    }
}

impl<T: ProcFile> From<&'static T> for Data<T> {
    fn from(data: &'static T) -> Self {
        Self {
            storage: Storage::Static(data),
        }
    }
}

impl<T: ProcFile> core::ops::Deref for Data<T> {
    type Target = T;

    fn deref(&self) -> &T {
        match &self.storage {
            Storage::Shared(data) => data,
            Storage::Static(data) => data,
        }
    }
}

struct FileData<T: ProcFile> {
    ops: bindings::proc_ops,
    data: Data<T>,
}

impl<T: ProcFile> FileData<T> {
    const OPS: bindings::proc_ops = {
        assert!(T::WRITE_MAX <= 256, "proc WRITE_MAX must not exceed 256");
        bindings::proc_ops {
            proc_open: match T::READ_MODE {
                ReadMode::Show => Some(open::<T>),
                ReadMode::Whole => None,
                ReadMode::Snapshot => Some(snapshot_open::<T>),
            },
            proc_read: match T::READ_MODE {
                ReadMode::Show if T::SPLICE => None,
                ReadMode::Show => Some(bindings::seq_read),
                ReadMode::Whole => Some(read::<T>),
                ReadMode::Snapshot => Some(snapshot_read::<T>),
            },
            proc_read_iter: match T::READ_MODE {
                ReadMode::Show if T::SPLICE => Some(bindings::seq_read_iter),
                ReadMode::Show => None,
                ReadMode::Whole | ReadMode::Snapshot => None,
            },
            proc_lseek: match T::READ_MODE {
                ReadMode::Show => Some(bindings::seq_lseek),
                ReadMode::Whole | ReadMode::Snapshot => Some(bindings::default_llseek),
            },
            proc_release: match T::READ_MODE {
                ReadMode::Show => Some(bindings::single_release),
                ReadMode::Whole => None,
                ReadMode::Snapshot => Some(snapshot_release::<T>),
            },
            proc_write: if T::WRITE_MAX == 0 && !T::FIRST_BYTE_WRITE {
                None
            } else {
                Some(write::<T>)
            },
            // SAFETY: all remaining fields are optional function pointers or integer flags.
            ..unsafe { core::mem::zeroed() }
        }
    };
}

struct File {
    entry: *mut bindings::proc_dir_entry,
    data: *mut c_void,
    free: unsafe fn(*mut c_void),
}

impl File {
    /// # Safety
    /// The parent and every directory resolved through name must outlive this file.
    unsafe fn new<T: ProcFile>(
        name: &CStr,
        mode: crate::Perm,
        parent: *mut bindings::proc_dir_entry,
        data: Data<T>,
    ) -> Result<Self> {
        let mut data = KBox::new(
            FileData::<T> {
                ops: FileData::<T>::OPS,
                data,
            },
            GFP_KERNEL,
        )?;
        let raw = ptr::from_mut(&mut *data).cast();
        let entry =
            // SAFETY: The caller retains `parent` and any path directories. `name` is a live
            // NUL-terminated string, copied by procfs. The initialized boxed operations and data
            // stay at these addresses until `File::drop` removes the entry and drains callbacks;
            // on creation failure the entry is not published and the box can be dropped.
            unsafe { bindings::shim_proc_create(name.as_ptr().cast(), mode.mode(), parent, &data.ops, raw) };
        if entry.is_null() {
            return Err(ENOMEM);
        }
        if let ReadMode::Snapshot = T::READ_MODE {
            // SAFETY: the entry was just created and this File owns it; proc_set_size only
            // stores the size that stat reports.
            unsafe { bindings::proc_set_size(entry, T::READ_MAX as bindings::loff_t) };
        }
        let data = KBox::into_raw(data).cast();
        Ok(Self {
            entry,
            data,
            free: free::<T>,
        })
    }
}

/// # Safety
/// `data` is the owned FileData<T> box, after removal has drained all callbacks.
unsafe fn free<T: ProcFile>(data: *mut c_void) {
    // SAFETY: exactly the box allocated by File::new; proc_remove has drained all callbacks.
    drop(unsafe { KBox::from_raw(data.cast::<FileData<T>>()) });
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: this File owns the entry. Removal completes before dropping data or table.
        unsafe {
            bindings::shim_proc_remove(self.entry);
            (self.free)(self.data);
        }
    }
}

enum Child {
    File(File),
    Dir(KBox<Dir>),
}

struct Children(KVec<Child>);

impl Drop for Children {
    fn drop(&mut self) {
        while let Some(child) = self.0.pop() {
            // Read the payload so both variants' owning destructors run here, in reverse order.
            match child {
                Child::File(file) => drop(file),
                Child::Dir(dir) => drop(dir),
            }
        }
    }
}

/// An owner of entries directly under `/proc`, without an entry of its own.
pub struct Root {
    children: Children,
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __proc {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         dir: $dir:tt, entries: [$(
             { name: $file:literal, ty: ($ty:ty), unit: $unit:tt, data: $data:tt, perm: $mode:literal, },
         )*], },)*) => {
        $($($attrs)*
        /// Declared proc files and their registration method.
        #[allow(non_camel_case_types, reason = "declaration names are often uppercase")]
        $vis struct $name;
        $($attrs)*
        impl $name {
            /// Registers the files in declaration order. The returned guard removes them.
            $vis fn register(&self) -> ::kernel::prelude::Result<$crate::__proc!(@owner $dir)> {
                #[allow(unused_mut, reason = "an empty declaration has no entries to add")]
                let mut owner = $crate::__proc!(@new $dir);
                $(owner.add_file::<$ty>($crate::__c_str!($file), $crate::Perm::octal($mode),
                    $crate::__proc!(@data $unit $data))?;)*
                Ok(owner)
            }
        })*
    };
    (@owner []) => { $crate::procfs::Root };
    (@owner [$dir:literal]) => { $crate::procfs::Dir };
    (@new []) => { $crate::procfs::Root::new() };
    (@new [$dir:literal]) => { $crate::procfs::Dir::new($crate::__c_str!($dir))? };
    (@data [$unit:path] []) => { &$unit };
    (@data $unit:tt [$data:expr]) => { $data };
}

#[inline]
fn validate_name(name: &CStr) -> Result {
    if name.to_bytes().is_empty() || name.to_bytes().contains(&b'/') {
        return Err(EINVAL);
    }
    Ok(())
}

impl Root {
    /// Creates an empty owner. No allocation or filesystem operation occurs yet.
    pub fn new() -> Self {
        Self {
            children: Children(KVec::new()),
        }
    }

    /// Registers a root file, retained until this owner is dropped.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_file<T: ProcFile>(
        &mut self,
        name: &CStr,
        mode: crate::Perm,
        data: impl Into<Data<T>>,
    ) -> Result {
        validate_name(name)?;
        // SAFETY: a single component directly under proc has no independently owned parent.
        unsafe { self.add_file_at_path(name, mode, data) }
    }

    /// Registers a file at a proc path, retained until this owner is dropped.
    ///
    /// This supports existing directories that the caller does not own. An empty path
    /// returns `EINVAL`; slash-separated paths are passed to procfs for resolution.
    /// Deprecated for external callers: no in-tree consumer needs borrowed proc paths.
    /// Prefer [`Dir::add_file`] with an owned parent, or [`Root::add_file`] at the root.
    ///
    /// # Safety
    ///
    /// The caller guarantees that no lunar [`Dir`] or [`SubDir`] owns any directory on
    /// this path for longer than the returned entry lives. Every directory on the path
    /// must remain present throughout registration and until this `Root` removes the file.
    pub unsafe fn add_file_at_path<T: ProcFile>(
        &mut self,
        name: &CStr,
        mode: crate::Perm,
        data: impl Into<Data<T>>,
    ) -> Result {
        if name.to_bytes().is_empty() {
            return Err(EINVAL);
        }
        // SAFETY: the caller guarantees the lifetime of every resolved directory.
        let file = unsafe { File::new(name, mode, ptr::null_mut(), data.into())? };
        self.children.0.push(Child::File(file), GFP_KERNEL)?;
        Ok(())
    }

    /// Registers an owned directory and returns a handle that borrows this owner.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_dir(&mut self, name: &CStr) -> Result<SubDir<'_>> {
        add_dir(&mut self.children, name, ptr::null_mut())
    }
}

impl Default for Root {
    fn default() -> Self {
        Self::new()
    }
}

/// An owning top-level proc directory. Children always disappear before its own entry.
pub struct Dir {
    entry: *mut bindings::proc_dir_entry,
    children: Children,
}

impl Dir {
    /// Creates a top-level directory. Use [`Self::add_dir`] for owned subdirectories.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn new(name: &CStr) -> Result<Self> {
        Self::create(name, ptr::null_mut())
    }

    fn create(name: &CStr, parent: *mut bindings::proc_dir_entry) -> Result<Self> {
        validate_name(name)?;
        // SAFETY: parent is NULL or retained by the owner calling add_dir; name is copied by C.
        let entry = unsafe { bindings::shim_proc_mkdir(name.as_ptr().cast(), parent) };
        if entry.is_null() {
            return Err(ENOMEM);
        }
        Ok(Self {
            entry,
            children: Children(KVec::new()),
        })
    }

    /// Registers a file owned by this directory, using shared or static data.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_file<T: ProcFile>(
        &mut self,
        name: &CStr,
        mode: crate::Perm,
        data: impl Into<Data<T>>,
    ) -> Result {
        validate_name(name)?;
        // SAFETY: the single-component name cannot escape this owning directory.
        let file = unsafe { File::new(name, mode, self.entry, data.into())? };
        self.children.0.push(Child::File(file), GFP_KERNEL)?;
        Ok(())
    }

    /// Registers an owned subdirectory and borrows it; it cannot outlive this directory.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_dir(&mut self, name: &CStr) -> Result<SubDir<'_>> {
        add_dir(&mut self.children, name, self.entry)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        while let Some(child) = self.children.0.pop() {
            match child {
                Child::File(file) => drop(file),
                Child::Dir(dir) => drop(dir),
            }
        }
        // SAFETY: all owned children have been removed; this Dir owns its own proc entry.
        unsafe { bindings::shim_proc_remove(self.entry) };
    }
}

fn add_dir<'a>(
    children: &'a mut Children,
    name: &CStr,
    parent: *mut bindings::proc_dir_entry,
) -> Result<SubDir<'a>> {
    let dir = KBox::new(Dir::create(name, parent)?, GFP_KERNEL)?;
    children.0.push(Child::Dir(dir), GFP_KERNEL)?;
    match children.0.last_mut() {
        Some(Child::Dir(dir)) => Ok(SubDir { dir }),
        _ => Err(EINVAL),
    }
}

/// A borrowed subdirectory. Dropping the handle leaves the entry owned by its parent.
pub struct SubDir<'a> {
    dir: &'a mut Dir,
}

impl SubDir<'_> {
    /// Registers a file owned by this subdirectory.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_file<T: ProcFile>(
        &mut self,
        name: &CStr,
        mode: crate::Perm,
        data: impl Into<Data<T>>,
    ) -> Result {
        self.dir.add_file(name, mode, data)
    }

    /// Registers a nested directory, borrowing this handle.
    /// An empty name or a name containing `/` returns `EINVAL`.
    pub fn add_dir(&mut self, name: &CStr) -> Result<SubDir<'_>> {
        self.dir.add_dir(name)
    }
}

// SAFETY: entries are accessed through filesystem synchronization; the owner only unregisters.
unsafe impl Send for Root {}

// SAFETY: shared access exposes no mutation or callback data; methods require &mut self.
unsafe impl Sync for Root {}

// SAFETY: like Root, ownership can move; data is Arc<T> or &'static T with T: Sync.
unsafe impl Send for Dir {}

// SAFETY: mutation requires &mut self and procfs serializes registration/removal.
unsafe impl Sync for Dir {}

/// # Safety
/// VFS supplies a live inode/file for the proc entry registered with FileData<T>.
unsafe extern "C" fn open<T: ProcFile>(
    inode: *mut bindings::inode,
    file: *mut bindings::file,
) -> c_int {
    // SAFETY: active proc open; pde_data is the stable FileData<T> registered with this table.
    let data = unsafe { bindings::shim_proc_inode_data(inode) };
    // SAFETY: file is unopened and live; show receives the same protected data in seq.private.
    unsafe { bindings::single_open(file, Some(show::<T>), data) }
}

/// # Safety
/// `seq` is exclusively active in single_open/seq_read_iter and its private data is FileData<T>.
unsafe extern "C" fn show<T: ProcFile>(seq: *mut bindings::seq_file, _: *mut c_void) -> c_int {
    // SAFETY: single_open initialized private to our FileData<T>; rundown protects it.
    let data = unsafe { &*((*seq).private.cast::<FileData<T>>()) };
    // SAFETY: seq is live and exclusively used by this callback under the seq mutex.
    let seq = unsafe { SeqFile::from_raw(seq) };
    data.data.show(seq).map_or_else(|e| e.to_errno(), |()| 0)
}

/// # Safety
/// VFS supplies a live matching proc file and exclusive position pointer; buf is a user address.
unsafe extern "C" fn read<T: ProcFile>(
    file: *mut bindings::file,
    buf: *mut c_char,
    count: usize,
    pos: *mut bindings::loff_t,
) -> isize {
    let run = || -> Result<isize> {
        // SAFETY: live proc callback; the registered FileData<T> is protected by rundown.
        let data = unsafe { &*bindings::shim_proc_file_data(file).cast::<FileData<T>>() };
        // Read buffers up to 256 bytes use the stack and require no heap allocation.
        // Larger read buffers allocate `T::READ_MAX` bytes on the heap.
        let mut stack = [0u8; 256];
        let mut heap = if T::READ_MAX > stack.len() {
            KVec::from_elem(0u8, T::READ_MAX, GFP_KERNEL)?
        } else {
            KVec::new()
        };
        let bytes = if T::READ_MAX <= stack.len() {
            &mut stack[..T::READ_MAX]
        } else {
            &mut heap[..]
        };
        let len = data.data.read(bytes)?;
        if len > bytes.len() {
            return Err(EINVAL);
        }
        // SAFETY: the first len bytes are initialized and outlive the call; the helper checks
        // the user range and *pos, and after a partial fault returns and adds the bytes copied.
        Ok(unsafe {
            bindings::simple_read_from_buffer(buf.cast(), count, pos, bytes.as_ptr().cast(), len)
        })
    };
    run().unwrap_or_else(|e| e.to_errno() as isize)
}

/// # Safety
/// VFS supplies a live matching proc file; buf is a user address, checked by UserSlice.
unsafe extern "C" fn write<T: ProcFile>(
    file: *mut bindings::file,
    buf: *const c_char,
    count: usize,
    pos: *mut bindings::loff_t,
) -> isize {
    let run = || -> Result<usize> {
        const {
            assert!(T::WRITE_MAX <= 256, "proc WRITE_MAX must not exceed 256");
        }
        // SAFETY: live proc callback; rundown keeps the registered FileData<T> alive.
        let data = unsafe { &*bindings::shim_proc_file_data(file).cast::<FileData<T>>() };
        if let Some(len) = data.data.write_prefix_len(count) {
            let mut bytes = [0u8; 256];
            let len = len?.min(count).min(T::WRITE_MAX);
            UserSlice::new(crate::compat::user_ptr(buf.cast_mut().cast()), len)
                .reader()
                .read_slice(&mut bytes[..len])?;
            return data
                .data
                .write_prefix(&bytes[..len], count)
                .and_then(|written| {
                    if written <= count {
                        Ok(written)
                    } else {
                        Err(EINVAL)
                    }
                });
        }
        if T::FIRST_BYTE_WRITE {
            let mut byte = [0];
            let value = UserSlice::new(crate::compat::user_ptr(buf.cast_mut().cast()), 1)
                .reader()
                .read_slice(&mut byte)
                .map_or(0, |()| byte[0]);
            data.data.write_first_byte(value);
            return Ok(count);
        }
        if count > T::WRITE_MAX && !T::COPY_BEFORE_LIMIT {
            return Err(data.data.too_long(count));
        }
        let copied = count.min(T::WRITE_MAX);
        let mut bytes = [0u8; 257];
        UserSlice::new(crate::compat::user_ptr(buf.cast_mut().cast()), copied)
            .reader()
            .read_slice(&mut bytes[..copied])?;
        if count > T::WRITE_MAX {
            return Err(data.data.too_long(count));
        }
        // bytes[count] is the extra NUL, including for a zero-length write.
        let n = data.data.write_data(WriteData(&bytes[..=count]))?;
        if n > count {
            return Err(EINVAL);
        }
        Ok(n)
    };
    match run() {
        Ok(n) => {
            if T::WRITE_SEEKS {
                // SAFETY: the VFS passes the file's position, which this write call owns.
                unsafe { *pos += n as bindings::loff_t };
            }
            n as isize
        }
        Err(e) => e.to_errno() as isize,
    }
}

/// # Safety
/// VFS supplies a live inode/file for the proc entry registered with FileData<T>.
unsafe extern "C" fn snapshot_open<T: ProcFile>(
    inode: *mut bindings::inode,
    file: *mut bindings::file,
) -> c_int {
    let run = || -> Result<*mut u8> {
        // SAFETY: active proc open; pde_data is the stable FileData<T> registered with this table.
        let data = unsafe { &*bindings::shim_proc_inode_data(inode).cast::<FileData<T>>() };
        let mut snapshot = KVVec::from_elem(0u8, T::READ_MAX, GFP_KERNEL)?;
        if snapshot.capacity() != T::READ_MAX || data.data.read(&mut snapshot)? > T::READ_MAX {
            return Err(EINVAL);
        }
        let (bytes, _, _) = snapshot.into_raw_parts();
        Ok(bytes)
    };
    match run() {
        Ok(bytes) => {
            // SAFETY: file is being opened and not yet shared; release takes the snapshot back.
            unsafe { (*file).private_data = bytes.cast() };
            0
        }
        Err(e) => e.to_errno(),
    }
}

/// # Safety
/// VFS supplies a live file opened by snapshot_open, an exclusive position and a user address.
unsafe extern "C" fn snapshot_read<T: ProcFile>(
    file: *mut bindings::file,
    buf: *mut c_char,
    count: usize,
    pos: *mut bindings::loff_t,
) -> isize {
    // SAFETY: open stored a READ_MAX-byte snapshot that only release frees; the helper checks
    // the user range and *pos and copies at most the remaining bytes.
    unsafe {
        bindings::simple_read_from_buffer(
            buf.cast(),
            count,
            pos,
            (*file).private_data.cast_const(),
            T::READ_MAX,
        )
    }
}

/// # Safety
/// VFS calls this once, after the last read of a file that snapshot_open opened.
unsafe extern "C" fn snapshot_release<T: ProcFile>(
    _: *mut bindings::inode,
    file: *mut bindings::file,
) -> c_int {
    // SAFETY: private_data is the buffer of the READ_MAX-element KVVec that open took apart;
    // nothing reads it after release.
    drop(unsafe {
        KVVec::from_raw_parts((*file).private_data.cast::<u8>(), T::READ_MAX, T::READ_MAX)
    });
    0
}

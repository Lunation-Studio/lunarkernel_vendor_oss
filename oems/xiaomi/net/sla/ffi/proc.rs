// SPDX-License-Identifier: GPL-2.0-only

//! Native proc callbacks and the memory layout shared with SLA readers.

use core::{
    fmt::{
        self,
        Write, //
    },
    ptr::NonNull,
    sync::atomic::{
        AtomicU16,
        AtomicU32,
        AtomicU64,
        AtomicU8,
        Ordering, //
    }, //
};
use lunar::ffi::c_void;
use lunar::{
    bindings,
    prelude::*,
    sync::StaticMutex,
    uaccess::UserPtr, //
};

use crate::Sample;

const ENTRIES: usize = crate::ENTRIES as usize;
const PAGE_SIZE: usize = 1 << bindings::PAGE_SHIFT;
const RING_SIZE: usize = core::mem::size_of::<Ring>();
const PAGES: usize = RING_SIZE.div_ceil(PAGE_SIZE);
const _: () = assert!(RING_SIZE == 20480);

#[repr(C)]
struct Ring {
    magic: AtomicU32,
    total: AtomicU32,
    index: AtomicU32,
    reserved: AtomicU32,
    entries: [Entry; ENTRIES],
}

#[repr(C)]
struct Entry {
    timestamp: AtomicU64,
    size: AtomicU32,
    port: AtomicU16,
    direction: AtomicU8,
    discard: AtomicU8,
}

impl Entry {
    fn publish(&self, sample: Sample) {
        self.timestamp.store(sample.timestamp, Ordering::Relaxed);
        self.size.store(sample.size, Ordering::Relaxed);
        self.port.store(sample.port, Ordering::Relaxed);
        self.direction.store(sample.direction, Ordering::Relaxed);
        self.discard.store(sample.discard, Ordering::Relaxed);
    }
}

pub(super) struct Node(NonNull<bindings::proc_dir_entry>);

// SAFETY: Node owns removal of a proc entry. Procfs serializes teardown with file callbacks.
unsafe impl Send for Node {}

// SAFETY: Shared access supplies only a raw pointer, with operations requiring lifetime checks.
unsafe impl Sync for Node {}

impl Node {
    pub(super) fn raw(&self) -> *mut bindings::proc_dir_entry {
        self.0.as_ptr()
    }

    pub(super) fn root(name: &CStr) -> Result<Self> {
        // SAFETY: The C string is live for this registration in the top-level proc directory.
        let raw = unsafe { bindings::shim_proc_mkdir(name.as_char_ptr(), core::ptr::null_mut()) };
        Ok(Self(NonNull::new(raw).ok_or(ENOMEM)?))
    }

    /// # Safety
    /// Parent, ops and private data must remain live until this entry has drained.
    unsafe fn file(
        name: &CStr,
        parent: *mut bindings::proc_dir_entry,
        ops: &Ops,
        data: *mut c_void,
    ) -> Result<Self> {
        let name = name.as_char_ptr();
        // SAFETY: The caller retains the parent, operations and any private data.
        let raw = unsafe { bindings::shim_proc_create(name, 0o644, parent, &ops.0, data) };
        Ok(Self(NonNull::new(raw).ok_or(ENOMEM)?))
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        // SAFETY: This owner removes the entry once and procfs synchronously drains callbacks.
        unsafe { bindings::shim_proc_remove(self.raw()) };
    }
}

struct Ops(bindings::proc_ops);

// SAFETY: These immutable operation tables contain only static function pointers.
unsafe impl Sync for Ops {}

const NO_OPS: bindings::proc_ops = {
    // SAFETY: All-zero proc_ops denotes absent callbacks and zero flags.
    unsafe { core::mem::MaybeUninit::zeroed().assume_init() }
};

static CONFIG_LOCK: StaticMutex<()> = StaticMutex::new(());

static CONFIG: Ops = Ops(bindings::proc_ops {
    proc_open: Some(config_open),
    proc_read: Some(bindings::seq_read),
    proc_write: Some(config_write),
    proc_lseek: Some(bindings::seq_lseek),
    proc_release: Some(bindings::single_release),
    ..NO_OPS
});

static VOIP: Ops = Ops(bindings::proc_ops {
    proc_read: Some(voip_read),
    ..NO_OPS
});

static MMAP: Ops = Ops(bindings::proc_ops {
    proc_open: Some(ring_open),
    proc_read: Some(ring_read),
    proc_lseek: Some(bindings::default_llseek),
    proc_mmap: Some(ring_map),
    ..NO_OPS
});

static COUNTER: Ops = Ops(bindings::proc_ops {
    proc_open: Some(counter_open),
    proc_read: Some(bindings::simple_attr_read),
    proc_write: Some(bindings::simple_attr_write),
    proc_lseek: Some(bindings::generic_file_llseek),
    proc_release: Some(bindings::simple_attr_release),
    ..NO_OPS
});

pub(super) fn init() -> Result {
    CONFIG_LOCK.init(c_str!("sla_config"))
}

pub(super) fn config(root: *mut bindings::proc_dir_entry) -> Result<Node> {
    // SAFETY: Driver retains the parent, and this entry uses a static table and no private data.
    unsafe { Node::file(c_str!("config"), root, &CONFIG, core::ptr::null_mut()) }
}

pub(super) fn voip(root: *mut bindings::proc_dir_entry) -> Result<Node> {
    // SAFETY: Driver retains the parent, and this entry uses a static table and no private data.
    unsafe { Node::file(c_str!("sla_voip_state"), root, &VOIP, core::ptr::null_mut()) }
}

struct RingMemory(NonNull<Ring>);

// SAFETY: RingMemory uniquely owns the allocation. Shared fields used by the packet path are atomic.
unsafe impl Send for RingMemory {}

impl RingMemory {
    fn new() -> Result<Self> {
        // SAFETY: vmalloc_user allocates page-aligned, initialized zeroes suitable for mmap.
        let ptr = unsafe { bindings::vmalloc_user_noprof(RING_SIZE) }.cast::<Ring>();
        let ring = Self(NonNull::new(ptr).ok_or(ENOMEM)?);
        // SAFETY: The allocation is exclusively owned and has not been published.
        unsafe {
            (*ptr).magic.store(0x686a7379, Ordering::Relaxed);
            (*ptr).total.store(ENTRIES as u32, Ordering::Relaxed);
        }
        Ok(ring)
    }
}

impl Drop for RingMemory {
    fn drop(&mut self) {
        // SAFETY: The owner has drained procfs and detached from the packet path. Kernel vfree
        // drops the backing allocation reference; an existing mmap holds its own page refs.
        unsafe {
            core::ptr::write_bytes(self.0.as_ptr().cast::<u8>(), 0, RING_SIZE);
            bindings::vfree(self.0.as_ptr().cast());
        }
    }
}

struct BufferData {
    ring: RingMemory,
    bytes: AtomicU64,
}

pub(crate) struct Buffer {
    _stats: Option<Node>,
    _ring: Option<Node>,
    data: KBox<BufferData>,
}

impl Buffer {
    pub(crate) fn new(name: &[u8; 16]) -> Result<Self> {
        let len = name.iter().position(|byte| *byte == 0).ok_or(EINVAL)?;
        let data = KBox::new(
            BufferData {
                ring: RingMemory::new()?,
                bytes: AtomicU64::new(0),
            },
            GFP_KERNEL,
        )?;
        let private = core::ptr::from_ref(&*data).cast_mut().cast::<c_void>();
        let root = super::ROOT.load(Ordering::Acquire);
        if root.is_null() {
            return Err(ENOMEM);
        }
        let mut buffer = Self {
            _stats: None,
            _ring: None,
            data,
        };
        let mut node = [0; 23];
        node[..len].copy_from_slice(&name[..len]);
        node[len..len + 6].copy_from_slice(b"_mmap\0");
        let entry = CStr::from_bytes_with_nul(&node[..len + 6]).map_err(|_| EINVAL)?;
        // SAFETY: The config callback retains root; the owned node drains before data is freed.
        buffer._ring = Some(unsafe { Node::file(entry, root, &MMAP, private) }?);
        node[len..len + 7].copy_from_slice(b"_stats\0");
        let entry = CStr::from_bytes_with_nul(&node[..len + 7]).map_err(|_| EINVAL)?;
        // SAFETY: The same parent and private data remain live throughout stats callbacks.
        buffer._stats = Some(unsafe { Node::file(entry, root, &COUNTER, private) }?);
        Ok(buffer)
    }

    pub(crate) fn add(&self, len: u32) {
        self.data.bytes.fetch_add(u64::from(len), Ordering::Relaxed);
    }

    pub(crate) fn reset(&self) {
        self.data.bytes.store(0, Ordering::Relaxed);
    }

    pub(crate) fn publish(&mut self, index: u32, sample: Sample, next: u32, merged: bool) {
        let (index, next) = (index as usize, next as usize);
        if index >= ENTRIES || next >= ENTRIES {
            return;
        }
        // SAFETY: The live ring is retained by self. Published entries and cursor are atomic.
        let ring = unsafe { self.data.ring.0.as_ref() };
        ring.entries[index].publish(sample);
        if merged {
            ring.entries[next].publish(Sample {
                timestamp: 0,
                size: 0,
                port: 0,
                direction: 0,
                discard: 0,
            });
        }
        ring.index.store(next as u32, Ordering::Release);
    }
}

unsafe extern "C" fn ring_open(inode: *mut bindings::inode, file: *mut bindings::file) -> i32 {
    // SAFETY: The opened proc node retains BufferData and the file is live and unopened.
    unsafe { (*file).private_data = bindings::shim_proc_inode_data(inode) };
    0
}

unsafe extern "C" fn ring_read(
    file: *mut bindings::file,
    out: *mut c_char,
    len: usize,
    pos: *mut i64,
) -> isize {
    // SAFETY: Procfs pins the file and BufferData, and supplies the user destination and position.
    unsafe {
        let data = &*(*file).private_data.cast::<BufferData>();
        bindings::simple_read_from_buffer(
            out.cast(),
            len,
            pos,
            data.ring.0.as_ptr().cast(),
            RING_SIZE,
        )
    }
}

unsafe extern "C" fn ring_map(
    file: *mut bindings::file,
    vma: *mut bindings::vm_area_struct,
) -> i32 {
    // SAFETY: VFS holds the VMA lock and pins the file's callback data throughout mmap.
    unsafe {
        let bounds = (*vma).__bindgen_anon_1.__bindgen_anon_1;
        if (bounds.vm_end - bounds.vm_start) >> bindings::PAGE_SHIFT > PAGES as _ {
            return EINVAL.to_errno();
        }
        let data = &*(*file).private_data.cast::<BufferData>();
        let mut pages = core::array::from_fn::<_, PAGES, _>(|index| {
            bindings::vmalloc_to_page(
                data.ring
                    .0
                    .as_ptr()
                    .cast::<u8>()
                    .add(index * PAGE_SIZE)
                    .cast(),
            )
        });
        bindings::vm_map_pages_zero(vma, pages.as_mut_ptr(), pages.len() as _)
    }
}

unsafe extern "C" fn counter_open(inode: *mut bindings::inode, file: *mut bindings::file) -> i32 {
    // SAFETY: The proc inode and file are live and counter callbacks use its pinned BufferData.
    unsafe {
        bindings::simple_attr_open(
            inode,
            file,
            Some(counter_get),
            Some(counter_set),
            c_str!("%llu\n").as_char_ptr(),
        )
    }
}

unsafe extern "C" fn counter_get(data: *mut c_void, value: *mut u64) -> i32 {
    // SAFETY: Simple attr supplies a writable value and the proc entry pins BufferData.
    unsafe { *value = (*data.cast::<BufferData>()).bytes.load(Ordering::Relaxed) };
    0
}

unsafe extern "C" fn counter_set(data: *mut c_void, value: u64) -> i32 {
    // SAFETY: Simple attr passes the pinned BufferData as its private argument.
    unsafe {
        (*data.cast::<BufferData>())
            .bytes
            .store(value, Ordering::Relaxed)
    };
    0
}

unsafe extern "C" fn config_open(_: *mut bindings::inode, file: *mut bindings::file) -> i32 {
    // SAFETY: The proc file is live and has no initialized seq state before open.
    unsafe { bindings::single_open(file, Some(config_show), core::ptr::null_mut()) }
}

unsafe extern "C" fn config_show(seq: *mut bindings::seq_file, _: *mut c_void) -> i32 {
    let mut text = Text::new([0; 896]);
    let _ = crate::config_text(&mut text);
    // SAFETY: Seq is held by the proc file and text contains the initialized rendered prefix.
    unsafe { bindings::seq_write(seq, text.bytes.as_ptr().cast(), text.len) }
}

unsafe extern "C" fn config_write(
    _: *mut bindings::file,
    input: *const c_char,
    len: usize,
    _: *mut i64,
) -> isize {
    let mut text = [0; 127 * 6 + 18];
    if len == 0 {
        return 0;
    }
    let Some(buffer) = text.get_mut(..len) else {
        return EFAULT.to_errno() as isize;
    };
    if UserPtr::from_ptr(input.cast_mut().cast())
        .slice(len)
        .reader()
        .read_slice(buffer)
        .is_err()
    {
        return EFAULT.to_errno() as isize;
    }
    match CONFIG_LOCK.lock() {
        Ok(_lock) => {
            crate::command(&buffer[..len - 1]);
            len as isize
        }
        Err(error) => error.to_errno() as isize,
    }
}

unsafe extern "C" fn voip_read(
    _: *mut bindings::file,
    out: *mut c_char,
    len: usize,
    pos: *mut i64,
) -> isize {
    let mut text = Text::new([0; 21]);
    let _ = crate::voip_text(&mut text);
    // SAFETY: VFS supplies the destination and position, and the text prefix is initialized.
    unsafe {
        bindings::simple_read_from_buffer(
            out.cast(),
            len,
            pos,
            text.bytes.as_ptr().cast(),
            text.len,
        )
    }
}

struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    fn new(bytes: [u8; N]) -> Self {
        Self { bytes, len: 0 }
    }
}

impl<const N: usize> Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

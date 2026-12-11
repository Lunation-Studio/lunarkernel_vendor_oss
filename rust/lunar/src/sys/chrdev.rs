// SPDX-License-Identifier: GPL-2.0

//! Character devices with owned registration and per-open counted callback state.

use crate::ffi::{
    c_long,
    c_ulong,
    c_void, //
};
use crate::{
    bindings,
    compat::device_raw,
    device::Device,
    prelude::*,
    sysfs::{
        AttrGroup,
        ClassGroups, //
    }, //
};
use core::ptr::{
    self,
    NonNull, //
};
use kernel::{
    error::{
        from_err_ptr,
        to_result, //
    },
    fs::File,
    new_mutex,
    sync::{
        Arc,
        Mutex, //
    },
    types::{
        ForeignOwnable,
        Opaque, //
    },
    uaccess::{
        UserPtr,
        UserSlice, //
    }, //
};

pub use kernel::sync::poll::{
    PollCondVar,
    PollTable, //
};

/// A counted, synchronized fasync list for one character device.
#[derive(Clone)]
pub struct Fasync(Arc<Mutex<AsyncHead>>);

/// Native `kill_fasync` event bands accepted by the signal subsystem.
#[derive(Clone, Copy)]
pub enum Band {
    /// Input is available.
    Input = bindings::POLL_IN as isize,
    /// Output is possible.
    Output = bindings::POLL_OUT as isize,
    /// A message is available.
    Message = bindings::POLL_MSG as isize,
    /// An error occurred.
    Error = bindings::POLL_ERR as isize,
    /// Priority input is available.
    Priority = bindings::POLL_PRI as isize,
    /// The device has hung up.
    Hangup = bindings::POLL_HUP as isize,
}

struct AsyncHead(*mut bindings::fasync_struct);

// SAFETY: fasync list mutation is serialized by the mutex and kernel fasync locks.
unsafe impl Send for AsyncHead {}

impl Fasync {
    /// Creates an empty listener list.
    pub fn new() -> Result<Self> {
        Ok(Self(Arc::pin_init(
            new_mutex!(AsyncHead(ptr::null_mut())),
            GFP_KERNEL,
        )?))
    }

    /// Notifies listeners with a native signal and SIGIO band (for example POLL_IN).
    pub fn signal(&self, signal: u32, band: Band) {
        let mut list = self.0.lock();
        // SAFETY: the head is initialized and protected by this lock and native RCU.
        unsafe { bindings::kill_fasync(&mut list.0, signal as i32, band as i32) };
    }

    fn change(&self, fd: i32, file: *mut bindings::file, on: i32) -> Result<i32> {
        let mut list = self.0.lock();
        // SAFETY: this is an active VFS callback on file and the list is exclusively locked.
        let ret = unsafe { bindings::fasync_helper(fd, file, on, &mut list.0) };
        to_result(ret)?;
        Ok(ret)
    }
}

/// An fasync change tied to the current file and to its device's list.
pub struct AsyncChange<'a> {
    list: &'a Fasync,
    fd: i32,
    file: *mut bindings::file,
    on: i32,
}

impl AsyncChange<'_> {
    /// Whether this request adds a listener.
    pub fn enabling(&self) -> bool {
        self.on != 0
    }

    /// Applies this request with the native fasync helper.
    pub fn apply(self) -> Result<i32> {
        self.list.change(self.fd, self.file, self.on)
    }
}

/// A native ioctl argument that can be treated as an integer or checked user memory.
pub struct IoctlArg(c_ulong);

impl IoctlArg {
    /// Returns the numeric argument.
    pub fn value(&self) -> usize {
        self.0
    }

    /// Describes a user buffer. Reading and writing use the kernel's checked accessors.
    pub fn user_slice(&self, len: usize) -> UserSlice {
        UserSlice::new(UserPtr::from_addr(self.value()), len)
    }
}

/// Shared character device callbacks. File state is retained until VFS release.
pub trait FileOps: Send + Sync + 'static {
    /// Checks whether a new open is accepted.
    fn open(&self) -> Result {
        Ok(())
    }

    /// Handles a native ioctl. The compat-pointer option routes through this same callback.
    fn ioctl(&self, _: u32, _: &IoctlArg) -> Result<i32> {
        Err(ENOTTY)
    }

    /// Handles an fasync update. Release always removes the file from the list.
    fn fasync(&self, change: AsyncChange<'_>) -> Result<i32> {
        change.apply()
    }

    /// Registers wait queues through the table and returns the current readiness mask.
    fn poll(&self, _: &File, _: &PollTable<'_>) -> u32 {
        0
    }
}

/// Indicates which optional VFS operations to install. Disabled entries remain NULL.
pub struct Ops {
    /// Install unlocked_ioctl.
    pub ioctl: bool,
    /// Install the kernel's compat pointer conversion for the same ioctl ABI.
    pub compat_ptr: bool,
    /// Install fasync on this device's counted list.
    pub fasync: bool,
    /// Install the poll callback.
    pub poll: bool,
}

/// A static VFS table. VFS reads its owner even after dropping the file's cdev reference.
pub struct Table<T>(bindings::file_operations, core::marker::PhantomData<T>);

// SAFETY: the immutable table contains only C callbacks and the owning module pointer.
unsafe impl<T: FileOps> Sync for Table<T> {}

impl<T: FileOps> Table<T> {
    /// Builds a static table in the module whose callbacks it contains.
    ///
    /// # Safety
    /// `owner` must be the THIS_MODULE pointer of the crate instantiating the table.
    #[doc(hidden)]
    pub const unsafe fn build(owner: *mut bindings::module, ops: Ops) -> Self {
        assert!(!ops.compat_ptr || ops.ioctl);
        let fops = bindings::file_operations {
            owner,
            open: Some(open::<T>),
            release: Some(release::<T>),
            unlocked_ioctl: if ops.ioctl { Some(ioctl::<T>) } else { None },
            fasync: if ops.fasync { Some(fasync::<T>) } else { None },
            poll: if ops.poll { Some(poll::<T>) } else { None },
            #[cfg(CONFIG_COMPAT)]
            compat_ioctl: if ops.compat_ptr {
                Some(bindings::compat_ptr_ioctl)
            } else {
                None
            },
            // SAFETY: other fields are optional callbacks or zero-valued flags.
            ..unsafe { core::mem::zeroed() }
        };
        Self(fops, core::marker::PhantomData)
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __chrdev_ops {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident, ty: ($ty:ty),
        ioctl: ($ioctl:literal), compat_ptr: ($compat:literal), fasync: ($fasync:literal),
        poll: ($poll:literal), },)*) => {
        $($($attrs)*
        /// Native operations table for the declared character device.
        $vis static $name: $crate::chrdev::Table<$ty> = {
            #[cfg(MODULE)]
            extern "C" {
                static __this_module: ::kernel::types::Opaque<$crate::bindings::module>;
            }

            #[cfg(MODULE)]
            // SAFETY: modpost defines this symbol for the same module containing the table.
            let owner = unsafe { __this_module.get() };
            #[cfg(not(MODULE))]
            let owner = ::core::ptr::null_mut();
            // SAFETY: the owner is the containing module, or NULL for built-in tables.
            unsafe { $crate::chrdev::Table::build(owner, $crate::chrdev::Ops {
                ioctl: $ioctl, compat_ptr: $compat, fasync: $fasync, poll: $poll,
            }) }
        };)*
    };
}

struct Region(bindings::dev_t);

impl Region {
    fn new(name: &CStr) -> Result<Self> {
        let mut devt = 0;
        // SAFETY: the output and terminated name are valid for this call.
        to_result(unsafe { bindings::alloc_chrdev_region(&mut devt, 0, 1, name.as_ptr().cast()) })?;
        Ok(Self(devt))
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: this owner reserved precisely one device number.
        unsafe { bindings::unregister_chrdev_region(self.0, 1) };
    }
}

/// A registered device class. Its name must live for the entire registration.
pub struct Class(Arc<ClassInner>);

struct ClassInner(NonNull<bindings::class>);

// SAFETY: device-core class registration and teardown are process-context operations.
unsafe impl Send for ClassInner {}

// SAFETY: the class is immutable to Rust, and device core serializes child registration.
unsafe impl Sync for ClassInner {}

impl Class {
    /// Creates a class with a permanent name.
    pub fn new(name: &'static CStr) -> Result<Self> {
        // SAFETY: the name is valid for the entire class lifetime.
        let raw = from_err_ptr(unsafe { bindings::class_create(name.as_ptr().cast()) })?;
        Ok(Self(Arc::new(
            ClassInner(NonNull::new(raw).ok_or(ENOMEM)?),
            GFP_KERNEL,
        )?))
    }

    /// Creates a class device, atomically publishing its typed sysfs group with the device.
    pub fn create<G: AttrGroup>(
        &self,
        parent: Option<&Device>,
        name: &CStr,
        data: &'static G::Data,
    ) -> Result<ClassDevice<G>> {
        let groups = ClassGroups::<G>::new(data)?;
        let parent = parent.map_or(ptr::null_mut(), device_raw);
        // SAFETY: the class is counted through the child lifetime, and device core retains
        // the supplied parent. The owned tables outlast device_unregister and its sysfs drain.
        let device = from_err_ptr(unsafe {
            bindings::device_create_with_groups(
                self.0 .0.as_ptr(),
                parent,
                0,
                ptr::null_mut(),
                groups.as_ptr(),
                c"%s".as_ptr().cast(),
                name.as_ptr().cast::<crate::ffi::c_char>(),
            )
        })?;
        Ok(ClassDevice {
            device,
            _class: self.0.clone(),
            _groups: groups,
        })
    }
}

impl Drop for ClassInner {
    fn drop(&mut self) {
        // SAFETY: all created children have been unregistered before the class owner drops.
        unsafe { bindings::class_destroy(self.0.as_ptr()) };
    }
}

/// A registered class-only device with one typed sysfs group.
pub struct ClassDevice<G: AttrGroup> {
    device: *mut bindings::device,
    _class: Arc<ClassInner>,
    _groups: ClassGroups<G>,
}

// SAFETY: the registration can be moved across tasks. Destruction drains the typed callbacks.
unsafe impl<G: AttrGroup> Send for ClassDevice<G> {}

// SAFETY: the device registration and its group tables are immutable through shared references.
unsafe impl<G: AttrGroup> Sync for ClassDevice<G> {}

impl<G: AttrGroup> Drop for ClassDevice<G> {
    fn drop(&mut self) {
        // SAFETY: this is the sole registration owner and groups stay live through rundown.
        unsafe { bindings::device_unregister(self.device) };
    }
}

struct Published(*mut c_void);

// SAFETY: the slot refers to a retained Arc of Send + Sync data only, under a mutex.
unsafe impl Send for Published {}

#[pin_data]
#[repr(C)]
struct Storage {
    dev: Opaque<bindings::device>,
    cdev: Opaque<bindings::lunar_cdev_storage>,
    fasync: Option<Fasync>,
    #[pin]
    published: Mutex<Option<Published>>,
}

/// The registration for one `/dev` node and its class. Live files retain the kernel device
/// through the cdev's parent reference and the Rust state through their own Arc.
pub struct Registration<T: FileOps> {
    _class: Class,
    _region: Region,
    storage: ADevice,
    _type: core::marker::PhantomData<T>,
}

struct ADevice(NonNull<Storage>);

// SAFETY: the reference retains an initialized device and the shared state is synchronized.
unsafe impl Send for ADevice {}

// SAFETY: the device and cdev use Opaque storage; published callback data is locked.
unsafe impl Sync for ADevice {}

impl ADevice {
    fn storage(&self) -> &Storage {
        // SAFETY: this counted device keeps the enclosing storage live.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for ADevice {
    fn drop(&mut self) {
        // SAFETY: this is the initial reference from device_initialize.
        unsafe { bindings::put_device(self.storage().dev.get()) };
    }
}

impl<T: FileOps> Registration<T> {
    /// Reserves one minor, creates its class and publishes the character device.
    pub fn new(
        name: &'static CStr,
        data: Arc<T>,
        table: &'static Table<T>,
        fasync: Option<Fasync>,
    ) -> Result<Self> {
        if fasync.is_some() != table.0.fasync.is_some() {
            return Err(EINVAL);
        }
        let region = Region::new(name)?;
        let class = Class::new(name)?;
        let storage = KBox::pin_init(
            pin_init!(Storage {
                dev: Opaque::new(bindings::device::default()),
                cdev: Opaque::uninit(),
                fasync,
                published <- new_mutex!(None),
            }),
            GFP_KERNEL,
        )?;
        // SAFETY: the box stays pinned at the same address under device-core ownership.
        let raw = KBox::into_raw(unsafe { Pin::into_inner_unchecked(storage) });
        // SAFETY: ownership was just transferred, with no concurrent device-core access yet.
        let entry = unsafe { &*raw };
        let dev = entry.dev.get();
        // SAFETY: dev is unpublished and stable; after device_initialize its reference owns
        // storage. The release trampoline lives in lunar even when the consumer is unloaded.
        unsafe {
            (*dev).release = Some(device_release);
            bindings::device_initialize(dev);
            (*dev).devt = region.0;
            (*dev).class = class.0 .0.as_ptr();
        }
        // SAFETY: the raw box is non-null and device_initialize installed its initial ref.
        let storage = ADevice(unsafe { NonNull::new_unchecked(raw) });
        let cdev = entry.cdev.get().cast::<bindings::cdev>();
        // SAFETY: name is a terminated argument, and the opaque storage has C's size and
        // alignment. Bindgen computes the module pointer offset in exactly that C type.
        unsafe {
            to_result(bindings::dev_set_name(
                dev,
                c"%s".as_ptr().cast(),
                name.as_ptr().cast::<crate::ffi::c_char>(),
            ))?;
            bindings::cdev_init(cdev, &table.0);
            cdev.cast::<u8>()
                .add(bindings::lunar_cdev_layout_LUNAR_CDEV_OWNER_OFFSET as usize)
                .cast::<*mut bindings::module>()
                .write(table.0.owner);
            to_result(bindings::cdev_device_add(cdev, dev))?;
        }
        *entry.published.lock() = Some(Published(data.into_foreign()));
        Ok(Self {
            storage,
            _class: class,
            _region: region,
            _type: core::marker::PhantomData,
        })
    }
}

impl<T: FileOps> Drop for Registration<T> {
    fn drop(&mut self) {
        let entry = self.storage.storage();
        let data = entry.published.lock().take();
        // SAFETY: the registration owns both devices. Revocation rejects racing opens and
        // cdev_device_del drains sysfs before dropping the registration's references.
        unsafe { bindings::cdev_device_del(entry.cdev.get().cast(), entry.dev.get()) };
        if let Some(data) = data {
            // SAFETY: take transferred the slot's counted reference after excluding open.
            drop(unsafe { Arc::<T>::from_foreign(data.0) });
        }
    }
}

unsafe extern "C" fn device_release(dev: *mut bindings::device) {
    // SAFETY: dev is the first repr(C) field. No device, cdev or file reference remains.
    drop(unsafe { KBox::from_raw(dev.cast::<Storage>()) });
}

unsafe fn storage<'a>(inode: *mut bindings::inode) -> &'a Storage {
    // SAFETY: these callbacks run only while VFS holds a cdev reference to the cdev embedded
    // in Storage, retaining its parent device for the full borrow.
    unsafe {
        &*((*inode)
            .__bindgen_anon_5
            .i_cdev
            .cast::<u8>()
            .sub(core::mem::offset_of!(Storage, cdev))
            .cast::<Storage>())
    }
}

unsafe extern "C" fn open<T: FileOps>(
    inode: *mut bindings::inode,
    file: *mut bindings::file,
) -> i32 {
    let run = || -> Result {
        // SAFETY: this callback is installed only in a Storage fops table, retained by VFS.
        let entry = unsafe { storage(inode) };
        let data: Arc<T> = {
            let guard = entry.published.lock();
            let published = guard.as_ref().ok_or(ENODEV)?;
            // SAFETY: this fops table matches T and the locked slot retains the reference.
            unsafe { Arc::<T>::borrow(published.0) }.into()
        };
        data.open()?;
        // SAFETY: the file is being opened and private_data is our exclusive slot.
        unsafe { (*file).private_data = data.into_foreign() };
        Ok(())
    };
    run().map_or_else(Error::to_errno, |()| 0)
}

unsafe extern "C" fn release<T: FileOps>(
    inode: *mut bindings::inode,
    file: *mut bindings::file,
) -> i32 {
    // SAFETY: VFS has retained the table and file, which was opened successfully exactly once.
    unsafe {
        if let Some(list) = &storage(inode).fasync {
            let _ = list.change(-1, file, 0);
        }
        drop(Arc::<T>::from_foreign((*file).private_data));
    }
    0
}

unsafe extern "C" fn ioctl<T: FileOps>(
    file: *mut bindings::file,
    cmd: u32,
    arg: c_ulong,
) -> c_long {
    // SAFETY: the successful open placed a T reference in the file through release.
    let data = unsafe { Arc::<T>::borrow((*file).private_data) };
    data.ioctl(cmd, &IoctlArg(arg))
        .unwrap_or_else(Error::to_errno) as c_long
}

unsafe extern "C" fn fasync<T: FileOps>(fd: i32, file: *mut bindings::file, on: i32) -> i32 {
    // SAFETY: this fops callback follows successful open. The file retains its storage and Arc.
    let (entry, data) = unsafe {
        (
            storage((*file).f_inode),
            Arc::<T>::borrow((*file).private_data),
        )
    };
    let Some(list) = &entry.fasync else {
        return EINVAL.to_errno();
    };
    data.fasync(AsyncChange { list, fd, file, on })
        .unwrap_or_else(Error::to_errno)
}

unsafe extern "C" fn poll<T: FileOps>(
    file: *mut bindings::file,
    table: *mut bindings::poll_table_struct,
) -> u32 {
    // SAFETY: VFS supplies a live open file and an optional live poll table.
    unsafe {
        let data = Arc::<T>::borrow((*file).private_data);
        data.poll(File::from_raw_file(file), &PollTable::from_raw(table))
    }
}

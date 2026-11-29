// SPDX-License-Identifier: GPL-2.0
//! Small miscdevice/ioctl API shared by 6.12 and 6.18. No file-private Rust allocation.
use crate::ffi::{
    c_int,
    c_long,
    c_ulong,
    c_void, //
};
use crate::{
    bindings,
    export::Argument, //
};
use core::ptr;
use kernel::{
    prelude::*,
    str::CStr,
    uaccess::UserSlice, //
};

/// A userspace address supplied by an ioctl. It is never dereferenced as a kernel pointer.
#[derive(Clone, Copy)]
pub struct UserArg(*mut c_void);

impl UserArg {
    /// Whether the original argument was NULL (some ABIs distinguish this from EFAULT).
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }

    /// The original ioctl scalar. Some ABIs use the argument as a number.
    /// This does not dereference the address or grant access to its memory.
    pub fn value(self) -> usize {
        self.0 as usize
    }

    /// A bounds-checked userspace slice; all accesses use copy_from/to_user.
    pub fn slice(self, len: usize) -> UserSlice {
        UserSlice::new(crate::compat::user_ptr(self.0), len)
    }

    /// Constructs an address token without dereferencing memory.
    #[doc(hidden)]
    pub fn from_address(address: *mut c_void) -> Self {
        Self(address)
    }

    /// Constructs a userspace address token from an embedded pointer field.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub fn from_value(value: usize) -> Self {
        Self(value as *mut c_void)
    }

    /// Copies into kernel memory, returning the uncopied byte count and zeroing the remainder.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub fn read_partial(self, buffer: &mut [u8]) -> usize {
        // SAFETY: the slice is writable and the uaccess helper validates the user address.
        unsafe {
            bindings::copy_from_user(buffer.as_mut_ptr().cast(), self.0, buffer.len() as _) as usize
        }
    }

    /// Copies to userspace, returning the uncopied byte count.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub fn write_partial(self, buffer: &[u8]) -> usize {
        // SAFETY: the slice is readable and the uaccess helper validates the user address.
        unsafe {
            bindings::copy_to_user(self.0, buffer.as_ptr().cast(), buffer.len() as _) as usize
        }
    }
}

/// Callback identity of int (*)(void __user *), retained until unregister drains readers.
#[derive(Clone, Copy)]
pub struct Handler(Option<unsafe extern "C" fn(*mut c_void) -> c_int>);

impl Handler {
    /// # Safety
    /// Function has the C callback ABI and stays live until every registry user has drained.
    #[doc(hidden)]
    pub const unsafe fn new(f: unsafe extern "C" fn(*mut c_void) -> c_int) -> Self {
        Self(Some(f))
    }

    /// Tests an invalid NULL registration without calling it.
    pub fn is_null(self) -> bool {
        self.0.is_none()
    }

    /// Typed C representation for a subsystem's direct registration call.
    pub fn as_raw(self) -> Option<unsafe extern "C" fn(*mut c_void) -> c_int> {
        self.0
    }

    /// Calls a registered handler while the registry holds its read lock.
    fn call(self, arg: UserArg) -> c_int {
        match self.0 {
            // SAFETY: Handler's invariant retains the C code and exact ABI; arg is a user address.
            Some(f) => unsafe { lunar_perf_ioctl_indirect(f, arg.0) },
            None => ENOENT.to_errno(),
        }
    }
}

// The build checks this shared indirect call against the C type reference in vmlinux.
#[no_mangle]
#[inline(never)]
unsafe extern "C" fn lunar_perf_ioctl_indirect(
    f: unsafe extern "C" fn(*mut c_void) -> c_int,
    arg: *mut c_void,
) -> c_int {
    // SAFETY: the owning registry retains its read lock and the function's C callback identity.
    unsafe { f(arg) }
}

/// A foreign callback admitted only by the export boundary's C lifetime contract.
/// Register native Rust handlers with [`ioctl_registrations!`](crate::ioctl_registrations)
/// to tie their lifetime to an unregister-on-drop owner.
#[derive(Clone, Copy)]
pub struct ForeignHandler(Handler);

impl ForeignHandler {
    /// Whether the foreign registration supplied a NULL callback.
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }

    /// Exact C representation, for diagnostics only; calling it remains unsafe.
    pub fn as_raw(self) -> Option<unsafe extern "C" fn(*mut c_void) -> c_int> {
        self.0.as_raw()
    }
}

impl crate::export::sealed_argument::Sealed for ForeignHandler {}

// SAFETY: the nullable pointer representation matches the exact C typedef. The C
// export's registration protocol retains foreign text until unregister drains readers.
unsafe impl Argument for ForeignHandler {
    type Raw = Option<unsafe extern "C" fn(*mut c_void) -> c_int>;
    type Borrowed<'a> = Self;

    fn valid(_: Self::Raw) -> bool {
        true
    }

    unsafe fn from_raw<'a>(raw: Self::Raw, _: u32, _: &'a ()) -> Self {
        Self(Handler(raw))
    }

    fn as_raw(&self) -> Self::Raw {
        self.0.as_raw()
    }
}

/// Ioctl-only miscdevice behaviour. The callback data must be permanent and shared.
///
/// All files of the device share the one `&'static Self`; there is no per-file data.
pub trait Ioctl: Sync + 'static {
    /// Handles the native ioctl.
    fn ioctl(&self, command: u32, arg: UserArg) -> c_long;

    /// Handles open after the misc core has acquired the module reference.
    ///
    /// Process context; may sleep. The misc core holds its global `misc_mtx` across this call
    /// (`misc_open` on both 6.12 and 6.18), so a slow call blocks every misc open: do not block
    /// for long, and do not take a lock that is held around `misc_register` or
    /// `misc_deregister`. An error fails the `open(2)` and [`Ioctl::release`] is not called for
    /// that file, so undo here whatever this call did before it failed.
    fn open(&self) -> Result {
        Ok(())
    }

    /// Handles the release of a file that [`Ioctl::open`] accepted.
    ///
    /// Called once per such file, when its last reference goes away: the last `close(2)` of
    /// every descriptor that `dup(2)`, `fork(2)` or descriptor passing made of it, including the
    /// ones closed by process exit. Process context; may sleep.
    fn release(&self) {}

    /// Enables forwarding through `compat_ptr_ioctl` for layout-compatible arguments.
    ///
    /// Only takes effect with `CONFIG_COMPAT`; otherwise 32-bit callers do not exist.
    const COMPAT_PTR: bool = false;
}

/// A module-local static operations table. Instantiate with miscdevice!.
pub struct Definition<T: Ioctl> {
    data: &'static T,
    ops: bindings::file_operations,
}

// SAFETY: the table is immutable and permanent; shared callbacks require T: Sync.
unsafe impl<T: Ioctl> Sync for Definition<T> {}

impl<T: Ioctl> Definition<T> {
    /// # Safety
    /// Owner must be the module instantiating the operations and callbacks.
    #[doc(hidden)]
    pub const unsafe fn new(data: &'static T, owner: *mut bindings::module) -> Self {
        Self {
            data,
            ops: bindings::file_operations {
                owner,
                open: Some(open::<T>),
                release: Some(release::<T>),
                unlocked_ioctl: Some(ioctl::<T>),
                #[cfg(CONFIG_COMPAT)]
                compat_ioctl: if T::COMPAT_PTR {
                    Some(bindings::compat_ptr_ioctl)
                } else {
                    None
                },
                // SAFETY: remaining C operation pointers are optional and flags are zero-valid.
                ..unsafe { core::mem::zeroed() }
            },
        }
    }

    /// Registers a misc device; the static name and operations outlive existing open files.
    pub fn register(&'static self, name: &'static CStr) -> Result<Registration<T>> {
        self.register_inner(name, 0)
    }

    /// Registers a misc device with explicit devnode permissions (0 leaves the default).
    pub fn register_mode(&'static self, name: &'static CStr, mode: u16) -> Result<Registration<T>> {
        self.register_inner(name, mode)
    }

    fn register_inner(&'static self, name: &'static CStr, mode: u16) -> Result<Registration<T>> {
        let mut data = KBox::new(
            DeviceData {
                device: bindings::miscdevice {
                    minor: 255,
                    name: name.as_char_ptr(),
                    fops: &self.ops,
                    mode,
                    // SAFETY: all omitted miscdevice fields are initialized by misc_register or optional.
                    ..unsafe { core::mem::zeroed() }
                },
                data: self.data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: KBox keeps the device address stable; data/name/ops are permanent.
        kernel::error::to_result(unsafe { bindings::misc_register(&mut data.device) })?;
        Ok(Registration { data })
    }
}

#[repr(C)]
struct DeviceData<T: Ioctl> {
    device: bindings::miscdevice,
    data: &'static T,
}

/// Removes the node on drop. Existing files retain static callbacks and static data.
pub struct Registration<T: Ioctl> {
    data: KBox<DeviceData<T>>,
}

// SAFETY: registration ownership may move; the KBox and all published addresses stay fixed.
unsafe impl<T: Ioctl> Send for Registration<T> {}

// SAFETY: no public operation mutates the registration; misc core serializes its own state.
unsafe impl<T: Ioctl> Sync for Registration<T> {}

impl<T: Ioctl> Drop for Registration<T> {
    fn drop(&mut self) {
        // SAFETY: registration succeeded and this is its unique teardown. Open files use no box data.
        unsafe { bindings::misc_deregister(&mut self.data.device) };
    }
}

unsafe extern "C" fn open<T: Ioctl>(_: *mut bindings::inode, file: *mut bindings::file) -> c_int {
    // SAFETY: misc_open retains the registered device and initializes private_data to its
    // address. device is first in DeviceData; copy the permanent T reference before calling
    // T::open, so that every file this table sees from now on holds a `&'static T`.
    let data = unsafe {
        let data = (*file).private_data.cast::<DeviceData<T>>();
        (*file).private_data = ((*data).data as *const T).cast_mut().cast();
        (*data).data
    };
    match data.open() {
        Ok(()) => 0,
        Err(error) => error.to_errno(),
    }
}

unsafe extern "C" fn release<T: Ioctl>(
    _: *mut bindings::inode,
    file: *mut bindings::file,
) -> c_int {
    // SAFETY: the VFS calls release once, for a live file whose open succeeded, and open stored
    // the permanent T in private_data before it could succeed. file_operations.owner retains
    // the module text and data.
    let data = unsafe { &*(*file).private_data.cast::<T>() };
    data.release();
    0
}

unsafe extern "C" fn ioctl<T: Ioctl>(file: *mut bindings::file, cmd: u32, arg: c_ulong) -> c_long {
    // SAFETY: the VFS calls unlocked_ioctl only with a live file whose open succeeded, and open
    // stored the permanent T in private_data before it could succeed. file_operations.owner
    // retains the module text and data.
    let data = unsafe { &*(*file).private_data.cast::<T>() };
    data.ioctl(cmd, UserArg(arg as *mut c_void))
}

/// Declares a module-local miscdevice table with the correct THIS_MODULE owner.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! miscdevice {
    (static $name:ident: $ty:ty = $data:expr;) => {
        static $name: $crate::miscdevice::Definition<$ty> = {
            // SAFETY: macro is instantiated in the module owning both callbacks and data.
            unsafe { $crate::miscdevice::Definition::new($data, crate::THIS_MODULE.as_ptr()) }
        };
    };
}

/// Defines a safe userspace handler and its checked int(void *) C entry trampoline.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! ioctl_handler {
    ($(#[$meta:meta])* $vis:vis fn $name:ident($arg:ident) => $handler:path;) => {
        $crate::ioctl_handler! { $(#[$meta])* $vis fn $name($arg) {
            const _: fn($crate::miscdevice::UserArg) -> i32 = $handler;
            $handler($arg)
        } }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident($arg:ident) $body:block) => {
        $(#[$meta])*
        $vis static $name: $crate::miscdevice::Handler = {
            fn callback($arg: $crate::miscdevice::UserArg) -> i32 $body
            #[export_name = concat!("lunar_callback.perf_ioctl.", module_path!(), "::", stringify!($name))]
            unsafe extern "C" fn bridge(raw: *mut $crate::ffi::c_void) -> i32 {
                callback($crate::miscdevice::UserArg::from_address(raw))
            }
            #[used]
            #[link_section = ".rodata..lunar_kcfi"]
            static KCFI: $crate::hooks::NamedKcfiRecord<unsafe extern "C" fn(*mut $crate::ffi::c_void) -> i32> =
                $crate::hooks::NamedKcfiRecord { function: bridge, caller: &b"lunar_rust_helper_perf_ioctl_type\0"[0], name: &concat!("lunar_callback.perf_ioctl.", module_path!(), "::", stringify!($name), "\0").as_bytes()[0] };
            // SAFETY: bridge is the audited C entry in this module; the registration owner
            // unregisters and drains readers before releasing its module lifetime.
            unsafe { $crate::miscdevice::Handler::new(bridge) }
        };
    };
}

/// Command-checked handler table. C registrants retain text until unregister drains readers.
/// Writers and invocations run in process context. Replacing or removing a handler takes
/// the write lock, so the old address is never called after unregister returns.
pub struct Registry<const N: usize> {
    lock: crate::sync::StaticRwsem,
    slots: [RegistrySlot; N],
}

struct RegistrySlot {
    cmd: core::sync::atomic::AtomicU32,
    function: core::sync::atomic::AtomicPtr<c_void>,
}

impl RegistrySlot {
    const fn new() -> Self {
        Self {
            cmd: core::sync::atomic::AtomicU32::new(0),
            function: core::sync::atomic::AtomicPtr::new(ptr::null_mut()),
        }
    }
}

impl<const N: usize> Registry<N> {
    /// Declares permanent storage, usable on first registration, even before module init.
    pub const fn new() -> Self {
        Self {
            lock: crate::sync::StaticRwsem::new(),
            slots: [const { RegistrySlot::new() }; N],
        }
    }

    /// Optionally names an unused lock; first use initializes it automatically.
    pub fn init(&'static self, name: &'static CStr) -> Result {
        self.lock.init(name)
    }

    /// Checks the low-byte command range, retaining the original registry ABI.
    pub fn valid(cmd: u32) -> bool {
        (cmd & 255) < N as u32
    }

    /// Stores a typed handler, returning whether this replaced an occupied slot.
    pub fn register(&'static self, cmd: u32, handler: ForeignHandler) -> Result<bool> {
        use core::sync::atomic::Ordering;
        if !Self::valid(cmd) || handler.is_null() {
            return Err(EINVAL);
        }
        let _guard = self.lock.write()?;
        let slot = &self.slots[(cmd & 255) as usize];
        let conflict = !slot.function.load(Ordering::Relaxed).is_null();
        slot.cmd.store(cmd, Ordering::Relaxed);
        slot.function.store(
            handler
                .as_raw()
                .map_or(ptr::null_mut(), |f| f as *mut c_void),
            Ordering::Release,
        );
        Ok(conflict)
    }

    /// Removes a slot and drains ongoing calls, returning the stock conflict condition.
    pub fn unregister(&'static self, cmd: u32) -> Result<bool> {
        use core::sync::atomic::Ordering;
        if !Self::valid(cmd) {
            return Err(EINVAL);
        }
        let _guard = self.lock.write()?;
        let slot = &self.slots[(cmd & 255) as usize];
        let conflict = slot.function.load(Ordering::Relaxed).is_null()
            || slot.cmd.load(Ordering::Relaxed) != cmd;
        slot.cmd.store(0, Ordering::Relaxed);
        slot.function.store(ptr::null_mut(), Ordering::Release);
        Ok(conflict)
    }

    /// Calls only an exactly matching full command, with the read lock held throughout.
    pub fn call(&'static self, cmd: u32, arg: UserArg) -> Result<c_int> {
        use core::sync::atomic::Ordering;
        if !Self::valid(cmd) {
            return Err(ERANGE);
        }
        let _guard = self.lock.read()?;
        let slot = &self.slots[(cmd & 255) as usize];
        if slot.cmd.load(Ordering::Relaxed) != cmd {
            return Err(ENOENT);
        }
        let address = slot.function.load(Ordering::Acquire);
        if address.is_null() {
            return Err(ENOENT);
        }
        // SAFETY: only typed C-ABI handlers enter this table; the read guard prevents their
        // unregister/replacement and the C API requires registrants to retain text until then.
        let callback = Handler(Some(unsafe {
            core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> c_int>(address)
        }));
        Ok(callback.call(arg))
    }
}

/// Instantiates module-owned registrations with a foreign ioctl registry.
///
/// # Safety
///
/// The specified C symbols must match the declared signatures. The registry must drain
/// readers on unregister, and the caller must own each registered command until drop.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! ioctl_registrations {
    (unsafe; $vis:vis struct $name:ident; register: $register:ident; unregister: $unregister:ident;) => {
        $vis struct $name<const N: usize> {
            commands: [u32; N],
        }
        impl<const N: usize> $name<N> {
            $vis fn new(handlers: [(u32, $crate::miscdevice::Handler); N]) -> Self {
                extern "C" {
                    fn $register(
                        cmd: u32,
                        function: Option<unsafe extern "C" fn(*mut $crate::ffi::c_void) -> i32>,
                    ) -> i32;
                }
                for (cmd, handler) in &handlers {
                    // SAFETY: Handler is the checked C ABI; this module's ownership token below
                    // unregisters all commands before its callback text or data can disappear.
                    unsafe {
                        $register(*cmd, handler.as_raw());
                    }
                }
                Self {
                    commands: handlers.map(|(cmd, _)| cmd),
                }
            }
        }
        impl<const N: usize> Drop for $name<N> {
            fn drop(&mut self) {
                extern "C" {
                    fn $unregister(cmd: u32) -> i32;
                }
                for cmd in &self.commands {
                    // SAFETY: each command belongs to this ownership token; write-lock removal
                    // drains every typed callback before the module's remaining resources drop.
                    unsafe {
                        $unregister(*cmd);
                    }
                }
            }
        }
    };
    ($($rest:tt)*) => {
        compile_error!("ioctl_registrations! requires an unsafe declaration with C register and unregister symbols");
    };
}

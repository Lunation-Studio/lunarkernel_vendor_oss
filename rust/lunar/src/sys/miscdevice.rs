// SPDX-License-Identifier: GPL-2.0
//! Small miscdevice/ioctl API shared by 6.12 and 6.18. A device declared with `file:` keeps a
//! [`File`] state per open file, behind a mutex; the others keep no file-private Rust data.
use crate::ffi::{
    c_int,
    c_void, //
};
use crate::{
    bindings,
    export::Argument, //
};
use core::ffi::CStr;
use core::ptr;
use kernel::{
    prelude::*,
    uaccess::UserSlice, //
};

#[path = "miscdevice/file.rs"]
mod file;

#[doc(hidden)]
pub use file::{
    __file_open,
    __file_read,
    __file_release, //
};
pub use file::{
    Fasync,
    File,
    ReadBuf, //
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
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn from_value(value: usize) -> Self {
        Self(value as *mut c_void)
    }

    /// Copies into kernel memory, returning the uncopied byte count and zeroing the remainder.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn read_partial(self, buffer: &mut [u8]) -> usize {
        // SAFETY: the slice is writable and the uaccess helper validates the user address.
        unsafe {
            bindings::copy_from_user(buffer.as_mut_ptr().cast(), self.0, buffer.len() as _) as usize
        }
    }

    /// Copies to userspace, returning the uncopied byte count.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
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

/// A module-local miscdevice descriptor declared by [`miscdevice!`](crate::miscdevice!).
pub struct Definition {
    name: &'static CStr,
    mode: crate::Perm,
    ops: bindings::file_operations,
}

// SAFETY: The descriptor is immutable and its operations belong to the owning module.
unsafe impl Sync for Definition {}

impl Definition {
    /// Builds a descriptor for a static operations table.
    ///
    /// # Safety
    /// `ops` must obey the VFS contracts and its owner must pin all the callbacks.
    #[doc(hidden)]
    pub const unsafe fn new(
        name: &'static CStr,
        mode: crate::Perm,
        ops: bindings::file_operations,
    ) -> Self {
        Self { name, mode, ops }
    }

    /// Registers the device with the declared name, permissions and operations.
    pub fn register(&'static self) -> Result<Registration> {
        let mut device = KBox::new(
            bindings::miscdevice {
                minor: 255,
                name: self.name.as_ptr().cast(),
                fops: &self.ops,
                mode: self.mode.mode(),
                // SAFETY: the remaining fields are optional or initialized by misc_register.
                ..unsafe { core::mem::zeroed() }
            },
            GFP_KERNEL,
        )?;
        // SAFETY: the box keeps the address stable, and name and operations are permanent.
        kernel::error::to_result(unsafe { bindings::misc_register(&mut *device) })?;
        Ok(Registration { device })
    }
}

/// Removes the device on drop. Open files retain the module's static operations table.
pub struct Registration {
    device: KBox<bindings::miscdevice>,
}

// SAFETY: the ownership can move while the box and all published addresses stay fixed.
unsafe impl Send for Registration {}

// SAFETY: shared access exposes no mutating operation, and misc core serializes its state.
unsafe impl Sync for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of the device, and open files retain no box data.
        unsafe { bindings::misc_deregister(&mut *self.device) };
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __miscdevice {
    ($({ attrs: $attrs:tt, vis: [$vis:vis,], name: $name:ident,
         device: $device:literal, perm: $mode:literal, file: $file:tt, open: $open:tt,
         release: $release:tt, read: $read:tt, write: $write:tt, poll: $poll:tt, ioctl: $ioctl:tt,
         fasync: $fasync:tt, compat_ptr: ($compat:literal), },)*) => {
        $($crate::__miscdevice!(@device $attrs [$vis,] $name $device $mode
            $file $open $release $read $write $poll $ioctl $fasync $compat);)*
    };
    (@device [$($attrs:tt)*] [$vis:vis,] $name:ident $device:literal $mode:literal
        [$($file:ty)?] [$($open:path)?] [$($release:path)?] [$($read:path)?] [$($write:path)?]
        [$($poll:path)?] [$($ioctl:path)?] [$($fasync:path)?] $compat:literal) => {
        $($attrs)*
        /// Declared miscdevice and its registration method.
        $vis static $name: $crate::miscdevice::Definition = {
            unsafe extern "C" fn lunar_open(
                inode: *mut $crate::bindings::inode, file: *mut $crate::bindings::file,
            ) -> $crate::ffi::c_int {
                // SAFETY: misc core supplied a live file. It starts with private_data pointing
                // at the miscdevice, which need not outlive the file. Discard that pointer.
                unsafe { (*file).private_data = ::core::ptr::null_mut() };
                let _ = inode;
                $crate::__miscdevice!(@open [$($file)?] inode file $($open)?)
            }
            unsafe extern "C" fn lunar_release(
                _: *mut $crate::bindings::inode, file: *mut $crate::bindings::file,
            ) -> $crate::ffi::c_int {
                let _ = file;
                $(
                    // A static: a const would give each use its own temporary list.
                    let list: &'static $crate::miscdevice::Fasync = &$fasync;
                    // SAFETY: the VFS releases a live file of this device once, after its last
                    // operation; as C fasync_helper(-1, file, 0, &list), this takes it off the
                    // list.
                    let _ = unsafe { $crate::miscdevice::Fasync::__change(list, -1, file, 0) };
                )?
                $(let callback: fn() = $release; callback();)?
                // SAFETY: as above; open stored the state of this type, or nothing on failure.
                $(unsafe { $crate::miscdevice::__file_release::<$file>(file) };)?
                0
            }
            $(unsafe extern "C" fn lunar_fasync(
                fd: $crate::ffi::c_int, file: *mut $crate::bindings::file, on: $crate::ffi::c_int,
            ) -> $crate::ffi::c_int {
                let list: &'static $crate::miscdevice::Fasync = &$fasync;
                // SAFETY: the VFS calls fasync for a live open file of this device.
                unsafe { $crate::miscdevice::Fasync::__change(list, fd, file, on) }
            })?
            $(unsafe extern "C" fn lunar_file_read(
                file: *mut $crate::bindings::file, buf: *mut $crate::ffi::c_char, len: usize,
                pos: *mut $crate::bindings::loff_t,
            ) -> isize {
                // SAFETY: the VFS reads a live file that open gave a state of this type.
                unsafe { $crate::miscdevice::__file_read::<$file>(file, buf, len, pos) }
            })?
            $(unsafe extern "C" fn lunar_ioctl(
                _: *mut $crate::bindings::file, cmd: u32, arg: $crate::ffi::c_ulong,
            ) -> $crate::ffi::c_long {
                let callback: fn(u32, $crate::miscdevice::UserArg) ->
                    ::kernel::prelude::Result<$crate::ffi::c_long> = $ioctl;
                match callback(cmd, $crate::miscdevice::UserArg::from_address(arg as *mut $crate::ffi::c_void)) {
                    Ok(value) => value,
                    Err(error) => error.to_errno() as $crate::ffi::c_long,
                }
            })?
            // SAFETY: the VFS fields accept zero or NULL and every operation carries the ABI
            // of its slot. The owner is the module containing the generated operations.
            unsafe {
                $crate::miscdevice::Definition::new($crate::__c_str!($device), $crate::Perm::octal($mode),
                    $crate::bindings::file_operations {
                        owner: crate::THIS_MODULE.as_ptr(),
                        open: Some(lunar_open),
                        release: Some(lunar_release),
                        read: $crate::__miscdevice!(@read [$($file)?] $($read)?),
                        write: $crate::__miscdevice!(@write $($write)?),
                        poll: $crate::__miscdevice!(@poll $($poll)?),
                        unlocked_ioctl: $crate::__miscdevice!(@ioctl lunar_ioctl $($ioctl)?),
                        fasync: $crate::__miscdevice!(@fasync $($fasync)?),
                        #[cfg(CONFIG_COMPAT)]
                        compat_ioctl: if $compat { Some($crate::bindings::compat_ptr_ioctl) } else { None },
                        ..::core::mem::zeroed()
                    })
            }
        };
    };
    (@open [] $inode:ident $file:ident) => { 0 };
    (@open [] $inode:ident $file:ident $callback:path) => {{
        let callback: fn() -> ::kernel::prelude::Result = $callback;
        match callback() { Ok(()) => 0, Err(error) => error.to_errno() }
    }};
    (@open [$ty:ty] $inode:ident $file:ident) => {{
        // SAFETY: the VFS opens a live file, whose private_data is NULL until here.
        unsafe {
            $crate::miscdevice::__file_open::<$ty>($inode, $file, ::kernel::static_lock_class!())
        }
    }};
    (@ioctl $entry:ident) => { None };
    (@ioctl $entry:ident $callback:path) => { Some($entry) };
    (@read []) => { None };
    (@read [$ty:ty]) => { Some(lunar_file_read) };
    (@read [] $callback:path) => {{
        let callback: extern "C" fn(*mut $crate::bindings::file, *mut $crate::ffi::c_char,
            usize, *mut $crate::bindings::loff_t) -> isize = $callback;
        Some(callback)
    }};
    (@write) => { None };
    (@write $callback:path) => {{
        let callback: extern "C" fn(*mut $crate::bindings::file, *const $crate::ffi::c_char,
            usize, *mut $crate::bindings::loff_t) -> isize = $callback;
        Some(callback)
    }};
    (@poll) => { None };
    (@poll $callback:path) => {{
        let callback: extern "C" fn(*mut $crate::bindings::file,
            *mut $crate::bindings::poll_table_struct) -> u32 = $callback;
        Some(callback)
    }};
    (@fasync) => { None };
    (@fasync $list:path) => { Some(lunar_fasync) };
}

/// The backend of [`#[lunar::ioctl_handler]`](crate::ioctl_handler): a safe userspace handler
/// and its checked int(void *) C entry trampoline; `fn HANDLER as entry(arg)` also exposes the
/// trampoline as `entry` for direct calls.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __ioctl_handler {
    ($(#[$meta:meta])* $vis:vis fn $name:ident $(as $entry:ident)? ($arg:ident) => $handler:path;) => {
        $crate::__ioctl_handler! { $(#[$meta])* $vis fn $name $(as $entry)? ($arg) {
            const _: fn($crate::miscdevice::UserArg) -> i32 = $handler;
            $handler($arg)
        } }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident as $entry:ident($arg:ident) $body:block) => {
        $crate::__ioctl_handler! { @define [$(#[$meta])*] $vis static $name = $name; $entry($arg) $body }
    };
    ($(#[$meta:meta])* $vis:vis fn $name:ident($arg:ident) $body:block) => {
        $(#[$meta])*
        $vis static $name: $crate::miscdevice::Handler = {
            $crate::__ioctl_handler! { @define [] const HANDLER = $name; bridge($arg) $body }
            HANDLER
        };
    };
    (@define [$(#[$meta:meta])*] $vis:vis $kind:ident $handler:ident = $name:ident; $entry:ident($arg:ident) $body:block) => {
        $(#[$meta])*
        #[export_name = concat!("lunar_callback.perf_ioctl.", module_path!(), "::", stringify!($name))]
        $vis unsafe extern "C" fn $entry(raw: *mut $crate::ffi::c_void) -> i32 {
            fn callback($arg: $crate::miscdevice::UserArg) -> i32 $body
            callback($crate::miscdevice::UserArg::from_address(raw))
        }
        $(#[$meta])*
        $vis $kind $handler: $crate::miscdevice::Handler = {
            #[used]
            #[link_section = ".rodata..lunar_kcfi"]
            static KCFI: $crate::hooks::NamedKcfiRecord<unsafe extern "C" fn(*mut $crate::ffi::c_void) -> i32> =
                $crate::hooks::NamedKcfiRecord { function: $entry, caller: &b"lunar_rust_helper_perf_ioctl_type\0"[0], name: &concat!("lunar_callback.perf_ioctl.", module_path!(), "::", stringify!($name), "\0").as_bytes()[0] };
            // SAFETY: bridge is the audited C entry in this module; the registration owner
            // unregisters and drains readers before releasing its module lifetime.
            unsafe { $crate::miscdevice::Handler::new($entry) }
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

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __ioctl_registrations {
    ($({ attrs: $attrs:tt, vis: [$vis:vis,], name: $name:ident,
         unsafe: (true), register: $register:ident, unregister: $unregister:ident, },)*) => {
        $($crate::__ioctl_registrations!(@define $attrs [$vis,] $name $register $unregister);)*
    };
    (@define [$($attrs:tt)*] [$vis:vis,] $name:ident $register:ident $unregister:ident) => {
        $($attrs)*
        /// Owns the ioctl commands registered by this module.
        $vis struct $name<const N: usize> {
            commands: [u32; N],
        }
        $($attrs)*
        impl<const N: usize> $name<N> {
            /// Registers the fixed command list and returns its ownership guard.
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
        $($attrs)*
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
}

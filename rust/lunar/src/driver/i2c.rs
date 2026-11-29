// SPDX-License-Identifier: GPL-2.0
// Ported from mainline v7.3 rust/kernel/i2c.rs, rewritten to the ACK r75 driver model
// (android17-6.18-2026-06_r75, ca332eba048a; the same as lunar's on 6.12).
// Changes: probe returns `Result<Pin<KBox<Self>>>`, remove takes the driver data back
// (`drvdata_obtain`) and calls `unbind`, shutdown borrows it, like r75 `platform`; registration
// through r75 `driver::RegistrationOps` (`RegType`); no `AsBusDevice`, no `Data<'bound>`; no
// ACPI table (lunar on 6.12 has no ACPI); `i2c_device_table!` takes the r75
// `of_device_table!` arguments; `Registration::new` returns `Result<impl PinInit<..>>` and only
// takes a `parent_dev` that is a child of the adapter (else the adapter's removal and
// `parent_dev`'s devres could both unregister the client); the
// transfer API below (`smbus_*`, `transfer`, `Msg`) is lunar's own, mainline has none.
// One source for both branches: on 6.18 it is built against the re-exported `kernel` modules.

//! I2C drivers and clients.
//!
//! C header: [`include/linux/i2c.h`](srctree/include/linux/i2c.h)
//!
//! Besides the driver binding that mainline has, [`I2cClient<Bound>`] has a small transfer API
//! shaped like the C one: the SMBus byte, word and I2C-block calls, and [`I2cClient::transfer`]
//! for plain I2C messages. All of them sleep: process context only, never in an interrupt
//! handler or under a spinlock.

#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
#[path = "i2c/raw.rs"]
mod raw;

#[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
pub use raw::RawMessage;

use crate::{
    bindings,
    device::{
        self,
        Bound, //
    },
    device_id::{
        RawDeviceId,
        RawDeviceIdIndex, //
    },
    devres::Devres,
    driver,
    of,
    prelude::*, //
};
use core::{
    convert::Infallible,
    marker::PhantomData,
    mem::offset_of,
    ptr::{
        self,
        NonNull, //
    }, //
};
use kernel::{
    build_assert,
    error::{
        from_err_ptr,
        from_result,
        to_result,
        Error,
        Result, //
    },
    str::CStr,
    types::{
        ARef,
        AlwaysRefCounted,
        Opaque, //
    },
    ThisModule, //
};

/// An I2C device id.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct DeviceId(bindings::i2c_device_id);

impl DeviceId {
    const I2C_NAME_SIZE: usize = 20;

    /// Creates a new device id from an I2C id string (at most 19 bytes).
    #[inline(always)]
    pub const fn new(id: &'static CStr) -> Self {
        let src = crate::compat::cstr_bytes_with_nul(id);
        build_assert!(src.len() <= Self::I2C_NAME_SIZE, "ID exceeds 20 bytes");
        // SAFETY: `i2c_device_id` is plain data; all zeroes is a valid value.
        let mut i2c: bindings::i2c_device_id = unsafe { core::mem::zeroed() };
        let mut i = 0;
        while i < src.len() {
            i2c.name[i] = src[i];
            i += 1;
        }

        Self(i2c)
    }
}

// SAFETY: `DeviceId` is a `#[repr(transparent)]` wrapper of `i2c_device_id` and does not add
// additional invariants, so it's safe to transmute to `RawType`.
unsafe impl RawDeviceId for DeviceId {
    type RawType = bindings::i2c_device_id;
}

// SAFETY: `DRIVER_DATA_OFFSET` is the offset to the `driver_data` field.
unsafe impl RawDeviceIdIndex for DeviceId {
    const DRIVER_DATA_OFFSET: usize = offset_of!(bindings::i2c_device_id, driver_data);

    fn index(&self) -> usize {
        self.0.driver_data
    }
}

/// The I2C id table of a driver.
pub type IdTable<T> = &'static dyn crate::device_id::IdTable<DeviceId, T>;

/// Creates an I2C [`IdTable`] with an "alias" for modpost.
#[macro_export]
macro_rules! i2c_device_table {
    ($table_name:ident, $module_table_name:ident, $id_info_type: ty, $table_data: expr) => {
        const $table_name: $crate::device_id::IdArray<
            $crate::i2c::DeviceId,
            $id_info_type,
            { $table_data.len() },
        > = $crate::device_id::IdArray::new($table_data);

        $crate::module_device_table!("i2c", $module_table_name, $table_name);
    };
}

/// An adapter for the registration of I2C drivers.
pub struct Adapter<T: Driver>(T);

// SAFETY: A call to `unregister` for a given instance of `RegType` is guaranteed to be valid if
// a preceding call to `register` has been successful.
unsafe impl<T: Driver + 'static> driver::RegistrationOps for Adapter<T> {
    type RegType = bindings::i2c_driver;

    unsafe fn register(
        idrv: &Opaque<Self::RegType>,
        name: &'static CStr,
        module: &'static ThisModule,
    ) -> Result {
        build_assert!(
            T::OF_ID_TABLE.is_some() || T::I2C_ID_TABLE.is_some(),
            "At least one of the OF and I2C tables must be present when registering an i2c driver"
        );

        let i2c_table = match T::I2C_ID_TABLE {
            Some(table) => table.as_ptr(),
            None => ptr::null(),
        };

        let of_table = match T::OF_ID_TABLE {
            Some(table) => table.as_ptr(),
            None => ptr::null(),
        };

        // SAFETY: It's safe to set the fields of `struct i2c_driver` on initialization.
        unsafe {
            (*idrv.get()).driver.name = name.as_char_ptr();
            (*idrv.get()).probe = Some(Self::probe_callback);
            (*idrv.get()).remove = Some(Self::remove_callback);
            (*idrv.get()).shutdown = Some(Self::shutdown_callback);
            (*idrv.get()).id_table = i2c_table;
            (*idrv.get()).driver.of_match_table = of_table;
        }

        // SAFETY: `idrv` is guaranteed to be a valid `RegType`.
        to_result(unsafe { bindings::i2c_register_driver(module.as_ptr(), idrv.get()) })
    }

    unsafe fn unregister(idrv: &Opaque<Self::RegType>) {
        // SAFETY: `idrv` is guaranteed to be a valid `RegType`.
        unsafe { bindings::i2c_del_driver(idrv.get()) }
    }
}

impl<T: Driver + 'static> Adapter<T> {
    extern "C" fn probe_callback(idev: *mut bindings::i2c_client) -> crate::ffi::c_int {
        // SAFETY: The I2C bus only ever calls the probe callback with a valid pointer to a
        // `struct i2c_client`.
        //
        // INVARIANT: `idev` is valid for the duration of `probe_callback()`.
        let idev = unsafe { &*idev.cast::<I2cClient<device::CoreInternal>>() };

        let info =
            Self::i2c_id_info(idev).or_else(|| <Self as driver::Adapter>::id_info(idev.as_ref()));

        from_result(|| {
            #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
            let data = match T::probe_with_status(idev, info) {
                Ok(data) => data,
                Err(error) => return Ok(error.status()),
            };
            #[cfg(not(CONFIG_LUNAR_RUST_BUS_IO))]
            let data = T::probe(idev, info)?;

            idev.as_ref().set_drvdata(data);
            Ok(0)
        })
    }

    extern "C" fn remove_callback(idev: *mut bindings::i2c_client) {
        // SAFETY: The I2C bus only ever calls the remove callback with a valid pointer to a
        // `struct i2c_client`.
        let idev = unsafe { &*idev.cast::<I2cClient<device::CoreInternal>>() };

        // SAFETY: `remove_callback` is only ever called after a successful call to
        // `probe_callback`, hence it's guaranteed that `Device::set_drvdata()` has been called
        // and stored a `Pin<KBox<T>>`.
        let data = unsafe { idev.as_ref().drvdata_obtain::<Pin<KBox<T>>>() };

        T::unbind(idev, data.as_ref());
    }

    extern "C" fn shutdown_callback(idev: *mut bindings::i2c_client) {
        // SAFETY: The I2C bus only ever calls the shutdown callback with a valid pointer to a
        // `struct i2c_client`, and only for a bound client (`i2c_device_shutdown()` checks
        // `dev->driver`).
        let idev = unsafe { &*idev.cast::<I2cClient<device::CoreInternal>>() };

        // SAFETY: The client is bound, so `probe_callback` succeeded and stored a
        // `Pin<KBox<T>>`, which stays there until `remove_callback`.
        let data = unsafe { idev.as_ref().drvdata_borrow::<Pin<KBox<T>>>() };

        T::shutdown(idev, data);
    }

    /// Returns the driver's private data from the matching entry in the I2C id table, if any.
    fn i2c_id_info(dev: &I2cClient) -> Option<&'static T::IdInfo> {
        let table = T::I2C_ID_TABLE?;

        // SAFETY:
        // - `table` has static lifetime, hence it's valid for reads;
        // - `dev` is guaranteed to be valid while it's alive, and so is `dev.as_raw()`.
        let raw_id = unsafe { bindings::i2c_match_id(table.as_ptr(), dev.as_raw()) };

        if raw_id.is_null() {
            return None;
        }

        // SAFETY: `DeviceId` is a `#[repr(transparent)]` wrapper of `struct i2c_device_id` and
        // does not add additional invariants, so it's safe to transmute.
        let id = unsafe { &*raw_id.cast::<DeviceId>() };

        Some(table.info(<DeviceId as RawDeviceIdIndex>::index(id)))
    }
}

impl<T: Driver + 'static> driver::Adapter for Adapter<T> {
    type IdInfo = T::IdInfo;

    crate::compat::driver_adapter_tables!(T::OF_ID_TABLE);
}

/// Declares a kernel module that exposes a single I2C driver.
///
/// # Examples
///
/// ```ignore
/// lunar::module_i2c_driver! {
///     type: MyDriver,
///     name: "Module name",
///     authors: ["Author name"],
///     description: "Description",
///     license: "GPL v2",
/// }
/// ```
#[macro_export]
macro_rules! module_i2c_driver {
    ($($f:tt)*) => {
        $crate::module_driver!(<T>, $crate::i2c::Adapter<T>, { $($f)* });
    };
}

/// The I2C driver trait.
///
/// Drivers must implement this trait in order to get an I2C driver registered. At least one of
/// [`Driver::I2C_ID_TABLE`] and [`Driver::OF_ID_TABLE`] must be set.
pub trait Driver: Send {
    /// The type holding driver private data about each device id supported by the driver.
    type IdInfo: 'static;

    /// The table of I2C device ids supported by the driver.
    const I2C_ID_TABLE: Option<IdTable<Self::IdInfo>> = None;

    /// The table of OF device ids supported by the driver.
    const OF_ID_TABLE: Option<of::IdTable<Self::IdInfo>> = None;

    /// I2C driver probe.
    ///
    /// Called when a new I2C client is added or discovered and matches the driver.
    fn probe(
        dev: &I2cClient<device::Core>,
        id_info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>>;

    /// Probes with an optional positive rejection status for legacy protocols.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    fn probe_with_status(
        dev: &I2cClient<device::Core>,
        id_info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>, driver::ProbeError> {
        Ok(Self::probe(dev, id_info)?)
    }

    /// I2C driver shutdown.
    ///
    /// Called at system shutdown, reboot and power-off for a bound client, not on unbind.
    /// Implementing this callback is optional.
    fn shutdown(dev: &I2cClient<device::Core>, this: Pin<&Self>) {
        let _ = (dev, this);
    }

    /// I2C driver unbind.
    ///
    /// Called when the client is unbound from the driver, before the driver data is dropped.
    /// Implementing this callback is optional; release resources in `Self::drop` otherwise.
    fn unbind(dev: &I2cClient<device::Core>, this: Pin<&Self>) {
        let _ = (dev, this);
    }
}

/// The C `struct i2c_adapter`.
///
/// # Invariants
///
/// The wrapped `struct i2c_adapter` is valid; [`I2cAdapter`] is always reference counted.
#[repr(transparent)]
pub struct I2cAdapter<Ctx: device::DeviceContext = device::Normal>(
    Opaque<bindings::i2c_adapter>,
    PhantomData<Ctx>,
);

impl<Ctx: device::DeviceContext> I2cAdapter<Ctx> {
    fn as_raw(&self) -> *mut bindings::i2c_adapter {
        self.0.get()
    }
}

impl I2cAdapter {
    /// Returns the bus number of the adapter.
    #[inline]
    pub fn index(&self) -> i32 {
        // SAFETY: `self.as_raw` is a valid pointer to a `struct i2c_adapter`.
        unsafe { (*self.as_raw()).nr }
    }

    /// Gets the adapter of bus `index`, holding a reference to it.
    #[inline]
    pub fn get(index: i32) -> Result<ARef<Self>> {
        // SAFETY: `i2c_get_adapter` accepts any index and returns either a referenced adapter or
        // NULL.
        let adapter = NonNull::new(unsafe { bindings::i2c_get_adapter(index) }).ok_or(ENODEV)?;

        // SAFETY: `adapter` is non-null and points to a live `i2c_adapter`; `I2cAdapter` is
        // `#[repr(transparent)]`, so the cast is valid. `i2c_get_adapter` returned it with an
        // incremented refcount, which the `ARef` takes over.
        Ok(unsafe { ARef::from_raw(adapter.cast::<I2cAdapter>()) })
    }
}

// SAFETY: Instances of `I2cAdapter` are always reference-counted.
unsafe impl AlwaysRefCounted for I2cAdapter {
    #[inline]
    fn inc_ref(&self) {
        // SAFETY: The existence of a shared reference guarantees that the adapter is registered
        // and its refcount non-zero, so getting it again by its number cannot fail.
        unsafe { bindings::i2c_get_adapter(self.index()) };
    }

    #[inline]
    unsafe fn dec_ref(obj: NonNull<Self>) {
        // SAFETY: The safety requirements guarantee that the refcount is non-zero.
        unsafe { bindings::i2c_put_adapter(obj.as_ref().as_raw()) }
    }
}

/// The C `struct i2c_board_info`: what [`Registration`] needs to create a client.
#[repr(transparent)]
pub struct I2cBoardInfo(bindings::i2c_board_info);

impl I2cBoardInfo {
    const I2C_TYPE_SIZE: usize = 20;

    /// Creates board info for a client of type `type_` (at most 19 bytes) at address `addr`.
    #[inline(always)]
    pub const fn new(type_: &'static CStr, addr: u16) -> Self {
        let src = crate::compat::cstr_bytes_with_nul(type_);
        build_assert!(src.len() <= Self::I2C_TYPE_SIZE, "Type exceeds 20 bytes");
        // SAFETY: `i2c_board_info` is plain data; all zeroes is a valid value.
        let mut info: bindings::i2c_board_info = unsafe { core::mem::zeroed() };
        let mut i: usize = 0;
        while i < src.len() {
            info.type_[i] = src[i];
            i += 1;
        }

        info.addr = addr;
        Self(info)
    }

    fn as_raw(&self) -> *const bindings::i2c_board_info {
        &self.0
    }
}

/// The C `struct i2c_client`.
///
/// # Invariants
///
/// The wrapped `struct i2c_client` is valid; [`I2cClient`] is always reference counted.
#[repr(transparent)]
pub struct I2cClient<Ctx: device::DeviceContext = device::Normal>(
    Opaque<bindings::i2c_client>,
    PhantomData<Ctx>,
);

impl<Ctx: device::DeviceContext> I2cClient<Ctx> {
    fn as_raw(&self) -> *mut bindings::i2c_client {
        self.0.get()
    }

    /// Returns the client's 7-bit (or 10-bit) address.
    pub fn addr(&self) -> u16 {
        // SAFETY: `self.as_raw()` is a valid pointer to a `struct i2c_client`.
        unsafe { (*self.as_raw()).addr }
    }

    /// Reads the flags supplied to the I2C client at registration.
    #[cfg(CONFIG_LUNAR_RUST_BUS_IO)]
    pub fn flags(&self) -> u16 {
        // SAFETY: flags are initialized before registration and remain live with the client.
        unsafe { (*self.as_raw()).flags }
    }
}

/// Converts the `s32` of an SMBus read: a negative errno or the value.
fn smbus_value(ret: i32) -> Result<u32> {
    if ret < 0 {
        Err(Error::from_errno(ret))
    } else {
        Ok(ret as u32)
    }
}

/// The SMBus I2C-block limit, `I2C_SMBUS_BLOCK_MAX`.
const BLOCK_MAX: usize = bindings::I2C_SMBUS_BLOCK_MAX as usize;

/// The transfer API. All calls sleep: process context only, never in an interrupt handler or
/// under a spinlock. `Bound` keeps the client and its adapter valid during the call.
impl I2cClient<Bound> {
    /// Receives one byte (SMBus "receive byte").
    pub fn smbus_read_byte(&self) -> Result<u8> {
        // SAFETY: `self.as_raw()` is a valid client.
        smbus_value(unsafe { bindings::i2c_smbus_read_byte(self.as_raw()) }).map(|v| v as u8)
    }

    /// Sends one byte (SMBus "send byte").
    pub fn smbus_write_byte(&self, value: u8) -> Result {
        // SAFETY: `self.as_raw()` is a valid client.
        to_result(unsafe { bindings::i2c_smbus_write_byte(self.as_raw(), value) })
    }

    /// Reads the byte at `command` (SMBus "read byte").
    pub fn smbus_read_byte_data(&self, command: u8) -> Result<u8> {
        // SAFETY: `self.as_raw()` is a valid client.
        smbus_value(unsafe { bindings::i2c_smbus_read_byte_data(self.as_raw(), command) })
            .map(|v| v as u8)
    }

    /// Writes `value` to `command` (SMBus "write byte").
    pub fn smbus_write_byte_data(&self, command: u8, value: u8) -> Result {
        // SAFETY: `self.as_raw()` is a valid client.
        to_result(unsafe { bindings::i2c_smbus_write_byte_data(self.as_raw(), command, value) })
    }

    /// Reads the little-endian word at `command` (SMBus "read word").
    pub fn smbus_read_word_data(&self, command: u8) -> Result<u16> {
        // SAFETY: `self.as_raw()` is a valid client.
        smbus_value(unsafe { bindings::i2c_smbus_read_word_data(self.as_raw(), command) })
            .map(|v| v as u16)
    }

    /// Writes the word `value` to `command`, little-endian (SMBus "write word").
    pub fn smbus_write_word_data(&self, command: u8, value: u16) -> Result {
        // SAFETY: `self.as_raw()` is a valid client.
        to_result(unsafe { bindings::i2c_smbus_write_word_data(self.as_raw(), command, value) })
    }

    /// Reads an I2C block of `buf.len()` bytes at `command` into `buf` and returns the number of
    /// bytes read. `buf.len()` must be 1 to 32 (`I2C_SMBUS_BLOCK_MAX`), else EINVAL.
    pub fn smbus_read_i2c_block_data(&self, command: u8, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() || buf.len() > BLOCK_MAX {
            return Err(EINVAL);
        }
        // `i2c_smbus_read_i2c_block_data` copies as many bytes as the adapter reports (a `u8`),
        // which can be more than were asked for; read into a buffer that holds any `u8` count and
        // copy out only what fits.
        let mut tmp = [0u8; 256];
        // SAFETY: `self.as_raw()` is a valid client; `tmp` holds the at most 255 bytes that the
        // call can copy.
        let n = smbus_value(unsafe {
            bindings::i2c_smbus_read_i2c_block_data(
                self.as_raw(),
                command,
                buf.len() as u8,
                tmp.as_mut_ptr(),
            )
        })? as usize;
        if n > buf.len() {
            return Err(EIO);
        }
        buf[..n].copy_from_slice(&tmp[..n]);
        Ok(n)
    }

    /// Writes `data` as an I2C block to `command`. `data.len()` must be 1 to 32
    /// (`I2C_SMBUS_BLOCK_MAX`), else EINVAL.
    pub fn smbus_write_i2c_block_data(&self, command: u8, data: &[u8]) -> Result {
        if data.is_empty() || data.len() > BLOCK_MAX {
            return Err(EINVAL);
        }
        // SAFETY: `self.as_raw()` is a valid client; `data` is valid for `data.len()` bytes,
        // which the call copies into its own buffer.
        to_result(unsafe {
            bindings::i2c_smbus_write_i2c_block_data(
                self.as_raw(),
                command,
                data.len() as u8,
                data.as_ptr(),
            )
        })
    }

    /// Transfers `msgs` to and from the client's address in one combined transaction and
    /// returns the number of messages transferred.
    ///
    /// Each message goes through a kmalloc'ed bounce buffer (marked `I2C_M_DMA_SAFE`): some
    /// controllers map `msg->buf` for DMA directly, and the caller's slices may live on the
    /// stack. Read results are copied back into the caller's slices after the transfer. A
    /// message is at most `u16::MAX` bytes, else EINVAL.
    pub fn transfer(&self, msgs: &mut [Msg<'_>]) -> Result<usize> {
        if msgs.is_empty() {
            return Ok(0);
        }
        let num = i32::try_from(msgs.len()).map_err(|_| EINVAL)?;
        // SAFETY: `self.as_raw()` is a valid client.
        let (addr, client_flags) = unsafe { ((*self.as_raw()).addr, (*self.as_raw()).flags) };
        // Like `i2c_master_send()`: a ten-bit client gets ten-bit messages.
        let base_flags = (u32::from(client_flags) & bindings::I2C_M_TEN) | bindings::I2C_M_DMA_SAFE;

        let mut bufs: KVec<KVec<u8>> = KVec::with_capacity(msgs.len(), GFP_KERNEL)?;
        let mut raw: KVec<bindings::i2c_msg> = KVec::with_capacity(msgs.len(), GFP_KERNEL)?;
        for msg in msgs.iter() {
            let (len, flags) = match msg {
                Msg::Read(b) => (b.len(), base_flags | bindings::I2C_M_RD),
                Msg::Write(b) => (b.len(), base_flags),
            };
            let len16 = u16::try_from(len).map_err(|_| EINVAL)?;
            let mut buf = KVec::with_capacity(len, GFP_KERNEL)?;
            match msg {
                Msg::Read(_) => buf.extend_with(len, 0, GFP_KERNEL)?,
                Msg::Write(b) => buf.extend_from_slice(b, GFP_KERNEL)?,
            }
            bufs.push(buf, GFP_KERNEL)?;
            let last = bufs.len() - 1;
            let buf = &mut bufs[last];
            raw.push(
                bindings::i2c_msg {
                    addr,
                    flags: flags as u16,
                    len: len16,
                    buf: buf.as_mut_ptr(),
                },
                GFP_KERNEL,
            )?;
        }

        let ret =
            // SAFETY: `self` retains a bound client and its adapter during this synchronous call.
            // `raw` contains `num` initialized messages with checked `u16` lengths. Each nonempty
            // buffer is its own initialized kmalloc allocation, exclusively accessible here and
            // retained in `bufs` until return, satisfying `I2C_M_DMA_SAFE`; a zero-length message
            // transfers no bytes, so its pointer is never accessed. The core locks the adapter.
            unsafe { bindings::i2c_transfer((*self.as_raw()).adapter, raw.as_mut_ptr(), num) };
        to_result(ret.min(0))?;

        for (msg, buf) in msgs.iter_mut().zip(bufs.iter()) {
            if let Msg::Read(b) = msg {
                b.copy_from_slice(buf);
            }
        }
        Ok(ret as usize)
    }
}

/// One message of an [`I2cClient::transfer`]: the direction and the caller's buffer. The address
/// is always the client's.
pub enum Msg<'a> {
    /// Read `.len()` bytes into the slice (`I2C_M_RD`).
    Read(&'a mut [u8]),
    /// Write the slice.
    Write(&'a [u8]),
}

// SAFETY: `I2cClient` is a transparent wrapper of a type that doesn't depend on `I2cClient`'s
// generic argument.
crate::impl_device_context_deref!(unsafe { I2cClient });

crate::impl_device_context_into_aref!(I2cClient);

// SAFETY: Instances of `I2cClient` are always reference-counted.
unsafe impl AlwaysRefCounted for I2cClient {
    fn inc_ref(&self) {
        // SAFETY: The existence of a shared reference guarantees that the refcount is non-zero.
        unsafe { bindings::get_device(ptr::addr_of_mut!((*self.as_raw()).dev)) };
    }

    unsafe fn dec_ref(obj: NonNull<Self>) {
        // SAFETY: The safety requirements guarantee that the refcount is non-zero.
        unsafe { bindings::put_device(ptr::addr_of_mut!((*obj.as_ref().as_raw()).dev)) }
    }
}

impl<Ctx: device::DeviceContext> AsRef<device::Device<Ctx>> for I2cClient<Ctx> {
    fn as_ref(&self) -> &device::Device<Ctx> {
        // SAFETY: By the type invariant of `Self`, `self.as_raw()` is a pointer to a valid
        // `struct i2c_client`.
        let dev = unsafe { ptr::addr_of_mut!((*self.as_raw()).dev) };

        // SAFETY: `dev` points to a valid `struct device`.
        unsafe { device::Device::from_raw(dev) }
    }
}

impl<Ctx: device::DeviceContext> TryFrom<&device::Device<Ctx>> for &I2cClient<Ctx> {
    type Error = Error;

    fn try_from(dev: &device::Device<Ctx>) -> Result<Self, Self::Error> {
        let raw = crate::compat::device_raw(dev);
        // SAFETY: `raw` is a valid pointer to a `struct device`.
        let client = unsafe { bindings::i2c_verify_client(raw) };
        if client.is_null() {
            return Err(EINVAL);
        }

        // SAFETY: `client` is the valid `struct i2c_client` that embeds `dev`, and `I2cClient`
        // is a transparent wrapper of it.
        Ok(unsafe { &*client.cast() })
    }
}

// SAFETY: A `I2cClient` is always reference-counted and can be released from any thread.
unsafe impl Send for I2cClient {}

// SAFETY: `I2cClient` can be shared among threads because all methods of `I2cClient`
// (i.e. `I2cClient<Normal>`) are thread safe.
unsafe impl Sync for I2cClient {}

/// A client created with `i2c_new_client_device()`, unregistered on drop.
///
/// # Invariants
///
/// `self.0` is a client that `i2c_new_client_device()` returned and that is not unregistered
/// yet.
pub struct Registration(NonNull<bindings::i2c_client>);

impl Registration {
    /// Creates a client on `adapter` from `info`; it is unregistered when `parent_dev` is unbound
    /// or the returned [`Devres`] is dropped.
    ///
    /// `parent_dev` must be a device on `adapter` (a child of the adapter's device, such as a
    /// client on it), as for `devm_i2c_new_dummy_device()`; otherwise this fails with `EINVAL`.
    /// Removing the adapter unregisters all of its children itself, unbinding each, so the
    /// client created here is unregistered by `parent_dev`'s devres before the adapter gets to
    /// it, and never twice.
    pub fn new<'a>(
        adapter: &I2cAdapter,
        info: &I2cBoardInfo,
        parent_dev: &'a device::Device<Bound>,
    ) -> Result<impl PinInit<Devres<Self>, Error> + 'a> {
        // SAFETY: `adapter.as_raw()` is a valid adapter, which embeds its device.
        let adap_dev = unsafe { ptr::addr_of_mut!((*adapter.as_raw()).dev) };
        // SAFETY: `parent_dev` is a valid device.
        if unsafe { (*crate::compat::device_raw(parent_dev)).parent } != adap_dev {
            return Err(EINVAL);
        }
        // SAFETY: `adapter` and `info` are valid; the call returns a client or an `ERR_PTR`.
        let raw = from_err_ptr(unsafe {
            bindings::i2c_new_client_device(adapter.as_raw(), info.as_raw())
        })?;
        let reg = Registration(NonNull::new(raw).ok_or(ENODEV)?);
        Ok(Devres::new::<Infallible>(parent_dev, reg))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: By the type invariant, `self.0` is a registered client.
        unsafe { bindings::i2c_unregister_device(self.0.as_ptr()) }
    }
}

// SAFETY: A `Registration` of a `struct i2c_client` can be released from any thread.
unsafe impl Send for Registration {}

// SAFETY: `Registration` has no methods that use the pointer through `&self`.
unsafe impl Sync for Registration {}

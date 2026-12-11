// SPDX-License-Identifier: GPL-2.0

//! SPI peripheral drivers and synchronous messages with explicitly owned DMA buffers.

use crate::{
    bindings,
    device::{
        CoreInternal,
        Device, //
    },
    device_id::{
        RawDeviceId,
        RawDeviceIdIndex, //
    },
    dma::{
        Rx,
        Tx, //
    },
    driver,
    of,
    prelude::*, //
};
use core::{
    marker::PhantomData,
    mem,
    ptr, //
};
use kernel::{
    error::to_result,
    types::Opaque,
    ThisModule, //
};

/// An SPI ID with an index into a typed match table.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct DeviceId(bindings::spi_device_id);

impl DeviceId {
    /// Creates an ID from a name of at most 31 bytes.
    pub const fn new(name: &'static CStr) -> Self {
        // SAFETY: the C ID contains only zero-valid scalar data.
        let mut raw: bindings::spi_device_id = unsafe { mem::zeroed() };
        let name = name.to_bytes_with_nul();
        assert!(name.len() <= raw.name.len());
        let mut index = 0;
        while index < name.len() {
            raw.name[index] = name[index];
            index += 1;
        }
        Self(raw)
    }
}

// SAFETY: the wrapper is transparent over this C ID.
unsafe impl RawDeviceId for DeviceId {
    type RawType = bindings::spi_device_id;
}

// SAFETY: the table index uses the native driver_data field.
unsafe impl RawDeviceIdIndex for DeviceId {
    const DRIVER_DATA_OFFSET: usize = mem::offset_of!(bindings::spi_device_id, driver_data);

    fn index(&self) -> usize {
        self.0.driver_data
    }
}

/// Driver SPI match table.
pub type IdTable<T> = &'static dyn crate::device_id::IdTable<DeviceId, T>;

/// Creates an SPI ID array and publishes its aliases through modpost.
#[macro_export]
macro_rules! spi_device_table {
    ($table:ident, $module_table:ident, $info:ty, $entries:expr) => {
        const $table: $crate::device_id::IdArray<$crate::spi::DeviceId, $info, { $entries.len() }> =
            $crate::device_id::IdArray::new($entries);
        $crate::module_device_table!("spi", $module_table, $table);
    };
}

/// An SPI driver. Its pinned data is returned to `unbind` and dropped during remove.
pub trait Driver: Send + 'static {
    /// Data associated with a matched ID.
    type IdInfo: 'static;
    /// Table for OF matches.
    const OF_ID_TABLE: Option<of::IdTable<Self::IdInfo>> = None;
    /// Table for SPI matches.
    const SPI_ID_TABLE: Option<IdTable<Self::IdInfo>> = None;

    /// Probes a peripheral with the matching data, if any.
    fn probe(
        probe: Probe<'_>,
        info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>, driver::ProbeError>;

    /// Removes a peripheral before the driver data is dropped.
    fn unbind(_dev: &SpiDevice, _data: Pin<&Self>) {}
}

/// Adapts an SPI driver to the kernel's pinned driver registration.
pub struct Adapter<T: Driver>(PhantomData<T>);

// SAFETY: Registration pins the driver, and unregister runs after a successful registration.
unsafe impl<T: Driver> driver::RegistrationOps for Adapter<T> {
    type RegType = bindings::spi_driver;

    unsafe fn register(
        drv: &Opaque<Self::RegType>,
        name: &'static crate::compat::DriverName,
        module: &'static ThisModule,
    ) -> Result {
        // SAFETY: registration exclusively initializes the pinned driver before publishing it.
        unsafe {
            (*drv.get()).driver.name = name.as_ptr().cast();
            (*drv.get()).driver.of_match_table =
                T::OF_ID_TABLE.map_or(ptr::null(), |ids| ids.as_ptr());
            (*drv.get()).id_table = T::SPI_ID_TABLE.map_or(ptr::null(), |ids| ids.as_ptr());
            (*drv.get()).probe = Some(Self::probe);
            (*drv.get()).remove = Some(Self::remove);
            to_result(bindings::__spi_register_driver(module.as_ptr(), drv.get()))
        }
    }

    unsafe fn unregister(drv: &Opaque<Self::RegType>) {
        // SAFETY: this is the SPI driver's live, registered driver member.
        unsafe { bindings::driver_unregister(ptr::addr_of_mut!((*drv.get()).driver)) };
    }
}

impl<T: Driver> Adapter<T> {
    extern "C" fn probe(raw: *mut bindings::spi_device) -> i32 {
        // SAFETY: SPI calls probe with a bound device valid throughout the callback.
        let dev = unsafe { &*raw.cast::<SpiDevice>() };
        match T::probe(Probe(dev), Self::match_info(dev)) {
            Ok(data) => {
                dev.core_device().set_drvdata(data);
                0
            }
            Err(error) => error.status(),
        }
    }

    extern "C" fn remove(raw: *mut bindings::spi_device) {
        // SAFETY: SPI remove follows a successful probe, and exclusively takes its drvdata.
        let (dev, data) = unsafe {
            let dev = &*raw.cast::<SpiDevice>();
            (dev, dev.core_device().drvdata_obtain::<Pin<KBox<T>>>())
        };
        T::unbind(dev, data.as_ref());
    }

    fn match_info(dev: &SpiDevice) -> Option<&'static T::IdInfo> {
        if let Some(ids) = T::OF_ID_TABLE {
            // SAFETY: the table is static and the device is live throughout matching.
            let matched = unsafe {
                bindings::of_match_device(ids.as_ptr(), crate::compat::device_raw(dev.device()))
                    .cast::<of::DeviceId>()
                    .as_ref()
            };
            if let Some(id) = matched {
                return Some(ids.info(id.index()));
            }
        }
        let ids = T::SPI_ID_TABLE?;
        // SAFETY: an SPI driver with this static table is bound during probe.
        let id = unsafe {
            bindings::spi_get_device_id(dev.raw())
                .cast::<DeviceId>()
                .as_ref()
        }?;
        Some(ids.info(id.index()))
    }
}

/// Access to the peripheral's configuration during probe.
pub struct Probe<'a>(&'a SpiDevice);

impl<'a> Probe<'a> {
    /// Borrows the bound peripheral.
    pub fn spi(&self) -> &'a SpiDevice {
        self.0
    }

    /// Adds mode bits before submitting transfers. Call `setup` to apply new settings.
    pub fn add_mode_flags(&mut self, flags: u32) {
        // SAFETY: configuration is exclusive to the probe callback before I/O is published.
        unsafe { (*self.0.raw()).mode |= flags };
    }

    /// Applies the configuration in process context before submitting transfers.
    pub fn setup(&mut self) -> Result {
        // SAFETY: the probed device remains live, and the core serializes setup on the bus.
        to_result(unsafe { bindings::spi_setup(self.0.raw()) })
    }
}

/// A peripheral borrowed during binding. The bus serializes bind and unbind.
#[repr(transparent)]
pub struct SpiDevice(Opaque<bindings::spi_device>);

impl SpiDevice {
    fn raw(&self) -> *mut bindings::spi_device {
        self.0.get()
    }

    fn core_device(&self) -> &Device<CoreInternal> {
        // SAFETY: SPI probe and remove run while the embedded device is bound.
        unsafe { Device::from_raw(ptr::addr_of_mut!((*self.raw()).dev)) }
    }

    /// The underlying device in bus callbacks.
    pub fn device(&self) -> &Device<crate::device::Core> {
        self.core_device()
    }

    /// Configured mode bits.
    pub fn mode(&self) -> u32 {
        // SAFETY: the device is live and mode is established by the SPI core before bind.
        unsafe { (*self.raw()).mode }
    }

    /// Configured bits per word.
    pub fn bits_per_word(&self) -> u8 {
        // SAFETY: the device is live and setup runs before probe.
        unsafe { (*self.raw()).bits_per_word }
    }

    /// Configured maximum speed in Hz.
    pub fn max_speed_hz(&self) -> u32 {
        // SAFETY: the device is live and setup runs before probe.
        unsafe { (*self.raw()).max_speed_hz }
    }

    /// Gets a configured chip-select by index.
    pub fn chip_select(&self, index: usize) -> Option<u8> {
        // SAFETY: chip select routing is established by the SPI core before bind.
        unsafe {
            let spi = self.raw();
            if index >= usize::from((*spi).num_chipselect) {
                return None;
            }
            (&(*spi).chip_select).get(index).copied()
        }
    }

    /// Submits these segments in one synchronous message. Borrows last until it returns.
    pub fn sync<const N: usize>(&self, mut transfers: [Transfer<'_>; N]) -> Result<u32> {
        let count = N.try_into().map_err(|_| EINVAL)?;
        let mut actual = 0;
        // SAFETY: Transfer is transparent over the C descriptor. The exclusive array borrow
        // pins descriptors and all DMA buffer borrows for the synchronous call.
        to_result(unsafe {
            bindings::lunar_rust_helper_spi_sync_transfers(
                self.raw(),
                transfers.as_mut_ptr().cast(),
                count,
                &mut actual,
            )
        })?;
        Ok(actual)
    }
}

/// Unit for an SPI transfer delay.
#[derive(Clone, Copy)]
pub enum Delay {
    /// Microseconds.
    Micros(u16),
    /// Nanoseconds.
    Nanos(u16),
    /// SPI clock cycles.
    Clocks(u16),
}

/// A segment of a synchronous SPI message, borrowing DMA-safe buffers.
#[repr(transparent)]
pub struct Transfer<'a> {
    raw: bindings::spi_transfer,
    _buffers: PhantomData<&'a mut [u8]>,
}

impl<'a> Transfer<'a> {
    /// Creates a transmit segment.
    pub fn write(data: Tx<'a>) -> Result<Self> {
        Self::new(Some(data), None)
    }

    /// Creates a receive segment.
    pub fn read(data: Rx<'a>) -> Result<Self> {
        Self::new(None, Some(data))
    }

    /// Creates a full-duplex segment with equally sized transmit and receive buffers.
    pub fn duplex(tx: Tx<'a>, rx: Rx<'a>) -> Result<Self> {
        if tx.0.len() != rx.0.len() {
            return Err(EINVAL);
        }
        Self::new(Some(tx), Some(rx))
    }

    fn new(tx: Option<Tx<'a>>, rx: Option<Rx<'a>>) -> Result<Self> {
        let len = tx
            .as_ref()
            .map(|buf| buf.0.len())
            .or_else(|| rx.as_ref().map(|buf| buf.0.len()))
            .ok_or(EINVAL)?;
        // SAFETY: the optional transfer members accept zero, and the bus initializes list nodes.
        let mut raw: bindings::spi_transfer = unsafe { mem::zeroed() };
        raw.len = len.try_into().map_err(|_| EINVAL)?;
        raw.tx_buf = tx.map_or(ptr::null(), |buf| buf.0.as_ptr().cast());
        raw.rx_buf = rx.map_or(ptr::null_mut(), |buf| buf.0.as_mut_ptr().cast());
        Ok(Self {
            raw,
            _buffers: PhantomData,
        })
    }

    /// Sets an override speed in Hz. Zero selects the device default.
    pub fn speed(mut self, hz: u32) -> Self {
        self.raw.speed_hz = hz;
        self
    }

    /// Requests a chip-select change after this segment.
    pub fn cs_change(mut self, value: bool) -> Self {
        self.raw.set_cs_change(u32::from(value));
        self
    }

    /// Sets a delay after this segment.
    pub fn delay(mut self, delay: Delay) -> Self {
        let (value, unit) = match delay {
            Delay::Micros(value) => (value, bindings::SPI_DELAY_UNIT_USECS),
            Delay::Nanos(value) => (value, bindings::SPI_DELAY_UNIT_NSECS),
            Delay::Clocks(value) => (value, bindings::SPI_DELAY_UNIT_SCK),
        };
        self.raw.delay = bindings::spi_delay {
            value,
            unit: unit as u8,
        };
        self
    }
}

// SPDX-License-Identifier: GPL-2.0-only

//! The pinned bus callbacks retain peripherals through probe and remove.

#![allow(unsafe_code)]

use core::ptr::NonNull;
use lunar::{
    device::{
        Core,
        Device, //
    },
    device_id::IdArray,
    driver::ProbeError,
    i2c,
    prelude::*,
    spi, //
};

use crate::{
    Binding,
    NAME, //
};

// The stock SPI driver matches its ID, but publishes neither an SPI alias nor an OF table.
const SPI_IDS: IdArray<spi::DeviceId, (), 1> = IdArray::new([(spi::DeviceId::new(NAME), ())]);

pub(crate) struct Bus(BusKind);

// SAFETY: only these probe callbacks construct Bus values. Binding drains work, IRQ and
// misc operations before remove returns. The state mutex serializes access on all tasks.
unsafe impl Send for Bus {}

impl Bus {
    pub(crate) fn spi(&self) -> Option<&spi::SpiDevice> {
        match &self.0 {
            // SAFETY: Binding retains the callback's bus lifetime until all readers are drained.
            BusKind::Spi(device) => Some(unsafe { device.as_ref() }),
            BusKind::I2c(_) => None,
        }
    }

    pub(crate) fn i2c(&self) -> Option<&i2c::I2cClient<Core>> {
        match &self.0 {
            // SAFETY: Binding retains the callback's bus lifetime until all readers are drained.
            BusKind::I2c(device) => Some(unsafe { device.as_ref() }),
            BusKind::Spi(_) => None,
        }
    }

    pub(crate) fn device(&self) -> &Device<Core> {
        match &self.0 {
            // SAFETY: both bus pointers are valid within Binding's drained lifetime.
            BusKind::Spi(device) => unsafe { device.as_ref() }.device(),
            // SAFETY: both bus pointers are valid within Binding's drained lifetime.
            BusKind::I2c(device) => unsafe { device.as_ref() }.as_ref(),
        }
    }
}

enum BusKind {
    Spi(NonNull<spi::SpiDevice>),
    I2c(NonNull<i2c::I2cClient<Core>>),
}

pub(crate) struct Spi(Binding);

impl spi::Driver for Spi {
    type IdInfo = ();
    const SPI_ID_TABLE: Option<spi::IdTable<()>> = Some(&SPI_IDS);

    fn probe(probe: spi::Probe<'_>, _info: Option<&()>) -> Result<Pin<KBox<Self>>, ProbeError> {
        let bus = Bus(BusKind::Spi(NonNull::from(probe.spi())));
        Ok(KBox::pin(Self(Binding::probe(bus, Some(probe))?), GFP_KERNEL).map_err(Error::from)?)
    }

    fn unbind(_dev: &spi::SpiDevice, data: Pin<&Self>) {
        pr_info!("stmvl53l5_spi_remove: Remove SPI");
        data.0.mark_stopping();
    }
}

pub(crate) struct I2c(Binding);

impl i2c::Driver for I2c {
    type IdInfo = ();
    const I2C_ID_TABLE: Option<i2c::IdTable<()>> = Some(&I2C_IDS);

    fn probe(device: &i2c::I2cClient<Core>, info: Option<&()>) -> Result<Pin<KBox<Self>>> {
        Self::probe_with_status(device, info).map_err(|error| match error {
            ProbeError::Errno(error) => error,
            ProbeError::Rejected(_) => EIO,
        })
    }

    fn probe_with_status(
        device: &i2c::I2cClient<Core>,
        _info: Option<&()>,
    ) -> Result<Pin<KBox<Self>>, ProbeError> {
        let bus = Bus(BusKind::I2c(NonNull::from(device)));
        Ok(KBox::pin(Self(Binding::probe(bus, None)?), GFP_KERNEL).map_err(Error::from)?)
    }

    fn unbind(_dev: &i2c::I2cClient<Core>, data: Pin<&Self>) {
        pr_info!("stmvl53l5_i2c_remove: Remove i2c");
        data.0.mark_stopping();
    }
}

lunar::i2c_device_table! {
    I2C_IDS {
        module_table: MODULE_I2C_IDS,
        entries: [
            (i2c::DeviceId::new(NAME), ()),
        ],
    },
}

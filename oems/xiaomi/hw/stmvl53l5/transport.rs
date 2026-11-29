// SPDX-License-Identifier: GPL-2.0-only

//! Synchronous register and bulk I/O.

use crate::{
    ffi::Bus,
    protocol, //
};
use core::ops::Range;
use lunar::{
    dma::DmaBuffer,
    i2c::RawMessage,
    pr_raw,
    prelude::*,
    spi::Transfer, //
};

pub(crate) struct Wire {
    pub(crate) bus: Bus,
    pub(crate) speed: u32,
    pub(crate) revision: u8,
    pub(crate) loading: bool,
    address: DmaBuffer,
    scalar: DmaBuffer,
}

enum Data<'a> {
    Read(&'a mut DmaBuffer),
    Write(&'a DmaBuffer),
}

impl Wire {
    pub(crate) fn new(bus: Bus) -> Result<Self> {
        let speed = if bus.spi().is_some() { 3_000_000 } else { 0 };
        Ok(Self {
            bus,
            speed,
            revision: 0,
            loading: false,
            address: DmaBuffer::zeroed(2)?,
            scalar: DmaBuffer::zeroed(4)?,
        })
    }

    fn speed(&self) -> u32 {
        self.bus.spi().map_or(0, |spi| {
            protocol::spi_speed(self.revision, self.loading, self.speed, spi.max_speed_hz())
        })
    }

    pub(crate) fn write(&mut self, index: u16, data: &DmaBuffer, bytes: Range<usize>) -> i32 {
        let speed = self.speed();
        Self::transfer(
            &self.bus,
            &mut self.address,
            speed,
            index,
            Data::Write(data),
            bytes,
        )
    }

    pub(crate) fn read(&mut self, index: u16, data: &mut DmaBuffer, len: usize) -> i32 {
        let speed = self.speed();
        Self::transfer(
            &self.bus,
            &mut self.address,
            speed,
            index,
            Data::Read(data),
            0..len,
        )
    }

    pub(crate) fn write_bytes(&mut self, index: u16, bytes: &[u8]) -> i32 {
        let speed = self.speed();
        self.scalar.as_mut_slice()[..bytes.len()].copy_from_slice(bytes);
        Self::transfer(
            &self.bus,
            &mut self.address,
            speed,
            index,
            Data::Write(&self.scalar),
            0..bytes.len(),
        )
    }

    pub(crate) fn read_bytes(&mut self, index: u16, bytes: &mut [u8]) -> i32 {
        let speed = self.speed();
        self.scalar.as_mut_slice()[..bytes.len()].copy_from_slice(bytes);
        let ret = Self::transfer(
            &self.bus,
            &mut self.address,
            speed,
            index,
            Data::Read(&mut self.scalar),
            0..bytes.len(),
        );
        bytes.copy_from_slice(&self.scalar.as_slice()[..bytes.len()]);
        ret
    }

    pub(crate) fn byte(&mut self, index: u16, byte: u8) -> i32 {
        self.write_bytes(index, &[byte])
    }

    pub(crate) fn page(&mut self, page: u8) -> i32 {
        self.byte(0x7fff, page)
    }

    fn transfer(
        bus: &Bus,
        address: &mut DmaBuffer,
        speed: u32,
        index: u16,
        mut data: Data<'_>,
        bytes: Range<usize>,
    ) -> i32 {
        let read = matches!(data, Data::Read(_));
        let count = bytes.len() as u32;
        protocol::last_status(protocol::chunks(index, count).map(|chunk| {
            let range = bytes.start + chunk.bytes.start..bytes.start + chunk.bytes.end;
            let status = if let Some(spi) = bus.spi() {
                address.as_mut_slice().copy_from_slice(&protocol::address(index, chunk.reg, Some(read)));
                let result = (|| {
                    let addr = Transfer::write(address.tx(0..2)?)?.speed(speed);
                    let body = match &mut data {
                        Data::Read(buf) => Transfer::read(buf.rx(range)?)?,
                        Data::Write(buf) => Transfer::write(buf.tx(range)?)?,
                    };
                    spi.sync([addr, body.speed(speed)])
                })();
                match result {
                    Ok(_) => 0,
                    Err(error) => {
                        let name = if read { "_stmvl53l5_spi_read" } else { "_stmvl53l5_spi_write" };
                        pr_raw!(err, "{}: spi_sync failed. {}", name, error.to_errno());
                        error.to_errno()
                    }
                }
            } else if let Some(i2c) = bus.i2c() {
                let mut address = protocol::address(index, chunk.reg, None);
                let addr = i2c.addr();
                let flags = i2c.flags();
                let len = range.len();
                match &mut data {
                    Data::Read(buf) => {
                        let messages = &mut [
                            RawMessage::write(addr, flags, &mut address),
                            RawMessage::read(addr, flags, &mut buf.as_mut_slice()[range]),
                        ];
                        let done = i2c.transfer_raw(messages).map_or_else(|err| err.to_errno(), |count| count as i32);
                        if done != 2 {
                            pr_raw!(err, "_stmvl53l5_i2c_read: i2c_transfer :{}, @{:x} index 0x{:x} len {}\n", done, addr, chunk.reg, len);
                        }
                        protocol::i2c_status(done, 2)
                    }
                    Data::Write(buf) => {
                        match KVec::from_elem(0u8, 1026, GFP_KERNEL | __GFP_ZERO) {
                            Ok(mut bounce) => {
                                bounce[..2].copy_from_slice(&address);
                                bounce[2..len + 2].copy_from_slice(&buf.as_slice()[range]);
                                let messages = &mut [RawMessage::write(addr, flags, &mut bounce[..len + 2])];
                                let done = i2c.transfer_raw(messages).map_or_else(|err| err.to_errno(), |count| count as i32);
                                if done != 1 {
                                    pr_raw!(err, "_stmvl53l5_i2c_write: i2c_transfer error :{}, index 0x{:x} len {} addr {:x}", done, chunk.reg, len, addr);
                                }
                                protocol::i2c_status(done, 1)
                            }
                            Err(_) => {
                                pr_raw!(err, "_stmvl53l5_i2c_write: Failed to allocated write buffer\n");
                                ENOMEM.to_errno()
                            }
                        }
                    }
                }
            } else {
                ENODEV.to_errno()
            };
            // Log every failing chunk, while returning only the final narrowed status.
            if status != 0 {
                if read {
                    pr_raw!(err, "stmvl53l5_read_multi: Read failure: {}\n", status as u16);
                } else {
                    pr_raw!(err, "stmvl53l5_write_multi: Write failure: {}\n", status as u16);
                }
            }
            status
        }))
    }
}

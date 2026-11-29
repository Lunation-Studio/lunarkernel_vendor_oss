// SPDX-License-Identifier: GPL-2.0-only

//! ROM boot and firmware upload for the two sensor revisions.

use crate::{
    protocol::{
        self,
        Patch,
        Tcpm,
        COMMS_MAX,
        DEVICE_ID,
        REV_L5,
        REV_L8, //
    },
    signed,
    Sensor,
    THIS_MODULE, //
};
use lunar::{
    device::Device,
    dma::DmaBuffer,
    firmware::{
        Firmware,
        FirmwareRequest, //
    },
    pr_raw,
    prelude::*,
    sync::aref::ARef,
    time::tick_millis, //
};

impl Sensor {
    pub(crate) fn check_rom(&mut self) -> i32 {
        let ret = self.wire.page(0);
        if ret < 0 {
            return ret;
        }
        let status = (|| {
            signed(self.read_ids())?;
            self.ui_status[1] = 0;
            let ret = self.wire.read_bytes(7, &mut self.ui_status[1..]);
            if ret == 0 {
                let mask = if self.wire.revision == REV_L8 {
                    0x20
                } else {
                    0x40
                };
                self.booted = self.ui_status[1] & mask != 0;
            }
            signed(ret)?;
            if !self.booted {
                if self.device_id != DEVICE_ID || !matches!(self.wire.revision, REV_L5 | REV_L8) {
                    return Err(-100);
                }
                let ret = self.wait_mcu_boot(1, 0, 0);
                self.wire.byte(14, 1);
                return Ok(ret);
            }
            Ok(ret)
        })();
        let status = status.unwrap_or_else(|error| error);
        let page = self.wire.page(2);
        if status == 0 {
            page
        } else {
            status
        }
    }

    pub(crate) fn load_fw(&mut self) -> i32 {
        let status = match self.firmware_name.as_ref() {
            Some(name) => {
                let device: &Device = self.wire.bus.device();
                FirmwareRequest::start(
                    &THIS_MODULE,
                    device,
                    name,
                    true,
                    ARef::from(device),
                    |_, firmware| firmware,
                )
                .and_then(|request| {
                    let firmware = request.wait();
                    if firmware.is_err() {
                        pr_raw!(
                            err,
                            "_stmvl53l5_fw_complete: failed to load file {}\n",
                            &**name
                        );
                    }
                    firmware
                })
            }
            None => Err(EINVAL),
        };
        self.fw_status = status.map_or_else(|err| err.to_errno(), |firmware| self.upload(firmware));
        self.fw_status.min(0)
    }

    fn upload(&mut self, firmware: Firmware) -> i32 {
        if firmware.size() < 24 {
            return EINVAL.to_errno();
        }
        let bytes = firmware.data();
        let Some([major, minor, build, revision]) = protocol::outer_version(bytes) else {
            return EINVAL.to_errno();
        };
        pr_raw!(
            info,
            "_stmvl53l5_load_fw: Binary ver {}.{}.{}.{}",
            major,
            minor,
            build,
            revision
        );
        let Some(payload) = protocol::payload(bytes) else {
            return EINVAL.to_errno();
        };
        let mut image = match DmaBuffer::zeroed(payload.len()) {
            Ok(buffer) => buffer,
            Err(error) => return error.to_errno(),
        };
        image.as_mut_slice().copy_from_slice(payload);
        let mut scratch = match DmaBuffer::zeroed(COMMS_MAX as usize) {
            Ok(buffer) => buffer,
            Err(error) => return error.to_errno(),
        };
        if image.as_slice().is_empty() {
            return -57;
        }
        let Some(patch) = Patch::parse(image.as_slice()) else {
            return EINVAL.to_errno();
        };
        match self.write_patch(&patch, &image, &mut scratch) {
            Ok(status) => status,
            Err(status) => {
                self.wire.page(2);
                status
            }
        }
    }

    fn write_patch(
        &mut self,
        patch: &Patch,
        image: &DmaBuffer,
        scratch: &mut DmaBuffer,
    ) -> Result<i32, i32> {
        if self.wire.revision == REV_L5 {
            signed(self.wire.page(2))?;
            signed(self.wire.byte(3, 0x12))?;
            signed(self.wire.page(1))?;
        } else {
            signed(self.wire.page(1))?;
            signed(self.wire.byte(6, 1))?;
        }
        let start = tick_millis();
        let mut ready = [0];
        while ready[0] & 4 == 0 {
            signed(self.wire.read_bytes(0x21, &mut ready))?;
            if protocol::expired(start, tick_millis(), 500) {
                return Err(-52);
            }
        }
        for (index, value) in [
            (0x7fff, 0),
            (0x0c, 1),
            (0x7fff, 0),
            (0x101, 0),
            (0x102, 0),
            (0x10a, 0),
            (0x4002, 1),
            (0x4002, 0),
            (0x103, 1),
            (0x10a, 3),
        ] {
            signed(self.wire.byte(index, value))?;
        }
        self.wire.loading = true;
        let status = self.write_tcpm(patch, image, scratch);
        self.wire.loading = false;
        signed(status)?;
        for block in [&patch.code, &patch.checksum_enable] {
            signed(self.wire.page(block.page as u8))?;
            let range = protocol::section(image.as_slice().len(), block.offset, block.size)
                .ok_or(EINVAL.to_errno())?;
            signed(self.wire.write(block.index as u16, image, range))?;
        }
        for (index, value) in [
            (0x7fff, 0),
            (0x400f, 0),
            (0x21a, 0x43),
            (0x21a, 3),
            (0x21a, 1),
            (0x21a, 0),
            (0x219, 0),
            (0x21b, 0),
            (0x7fff, 0),
        ] {
            signed(self.wire.byte(index, value))?;
        }
        signed(self.wire.write_bytes(0x114, &[0, 0, 0x42, 0]))?;
        signed(self.wire.byte(0x0b, 0))?;
        signed(self.wire.byte(0x0c, 0))?;
        signed(self.wire.byte(0x0b, 1))?;
        signed(self.wait_mcu_boot(1, 0, 50))?;
        signed(self.wire.page(2))?;
        let mut checksum = [0; 4];
        let status = signed(self.wire.read_bytes(0x2ffc, &mut checksum))?;
        if u32::from_be_bytes(checksum) != patch.checksum {
            return Err(-48);
        }
        Ok(status)
    }

    fn write_tcpm(&mut self, patch: &Patch, image: &DmaBuffer, scratch: &mut DmaBuffer) -> i32 {
        let mut tcpm = Tcpm::new(patch.tcpm.size);
        let mut status = 0;
        for page in (patch.tcpm.page as u8)..=11 {
            status = self.wire.page(page);
            if status < 0 {
                return status;
            }
            let capacity = tcpm.capacity(page);
            let mut pos = 0;
            while pos < capacity {
                let len = (capacity - pos).min(COMMS_MAX);
                let Some(range) = tcpm.take(len, patch.tcpm.offset, image.as_slice().len()) else {
                    return EINVAL.to_errno();
                };
                status = if range.len() < len as usize {
                    let padded = &mut scratch.as_mut_slice()[..len as usize];
                    padded.fill(0);
                    padded[..range.len()].copy_from_slice(&image.as_slice()[range]);
                    self.wire.write(pos as u16, scratch, 0..len as usize)
                } else {
                    self.wire.write(pos as u16, image, range)
                };
                if status != 0 {
                    return status;
                }
                pos += len;
            }
            if tcpm.end_page() {
                break;
            }
        }
        status
    }
}

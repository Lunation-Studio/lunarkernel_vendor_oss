// SPDX-License-Identifier: GPL-2.0-only

//! Sensor framing and firmware layout shared with the host tests.

use core::{
    mem::{
        offset_of,
        size_of, //
    },
    ops::Range, //
};

pub(crate) const CHUNK: u32 = 1024;
pub(crate) const COMMS_MAX: u32 = 0x140c;
pub(crate) const REV_L5: u8 = 2;
pub(crate) const REV_L8: u8 = 0x0c;
pub(crate) const DEVICE_ID: u8 = 0xf0;

pub(crate) struct Chunk {
    pub(crate) reg: u32,
    pub(crate) bytes: Range<usize>,
}

pub(crate) fn chunks(index: u16, count: u32) -> impl Iterator<Item = Chunk> {
    let chunks = count.div_ceil(CHUNK) as u16;
    (0..u32::from(chunks)).map(move |chunk| {
        let offset = (chunk * CHUNK) as u16;
        let len = (count - chunk * CHUNK).min(CHUNK) as usize;
        let start = usize::from(offset);
        Chunk {
            reg: u32::from(index) + u32::from(offset),
            bytes: start..start + len,
        }
    })
}

pub(crate) fn address(index: u16, reg: u32, spi_read: Option<bool>) -> [u8; 2] {
    let high = (reg >> 8) as u8;
    let high = match spi_read {
        Some(true) => high & 0x7f,
        Some(false) => high | 0x80,
        None => high,
    };
    [high, index as u8]
}

pub(crate) fn spi_speed(revision: u8, loading: bool, selected: u32, maximum: u32) -> u32 {
    if !loading && revision == REV_L8 {
        selected
    } else {
        maximum
    }
}

pub(crate) fn last_status(statuses: impl Iterator<Item = i32>) -> i32 {
    i32::from(statuses.fold(0, |_, status| status as u16))
}

pub(crate) fn i2c_status(result: i32, expected: i32) -> i32 {
    if result == expected {
        0
    } else {
        -93
    }
}

pub(crate) fn expired(start: u32, now: u32, timeout: u32) -> bool {
    now.wrapping_sub(start) > timeout
}

pub(crate) fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
}

pub(crate) fn outer_version(bytes: &[u8]) -> Option<[i32; 4]> {
    if bytes.len() < 24 {
        return None;
    }
    Some([
        word(bytes, 0)? as i32,
        word(bytes, 4)? as i32,
        word(bytes, 8)? as i32,
        word(bytes, 12)? as i32,
    ])
}

pub(crate) fn payload(bytes: &[u8]) -> Option<&[u8]> {
    let start = word(bytes, 16)? as usize;
    let end = start.checked_add(word(bytes, 20)? as usize)?;
    bytes.get(start..end)
}

pub(crate) fn section(len: usize, offset: u32, count: u32) -> Option<Range<usize>> {
    if count == 0 {
        return Some(0..0);
    }
    let start = offset as usize;
    let end = start.checked_add(count as usize)?;
    (end <= len).then_some(start..end)
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Block {
    pub(crate) offset: u32,
    pub(crate) size: u32,
    pub(crate) page: u32,
    pub(crate) index: u32,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Patch {
    version: [u32; 4],
    boot_flag: u32,
    patch_offset: u32,
    patch_size: u32,
    pub(crate) checksum: u32,
    pub(crate) tcpm: Block,
    unused: [u32; 12],
    pub(crate) checksum_enable: Block,
    pub(crate) code: Block,
    unused_tail: [u32; 8],
}

const _: () = {
    assert!(size_of::<Patch>() == 160);
    assert!(offset_of!(Patch, patch_offset) == 20 && offset_of!(Patch, tcpm) == 32);
    assert!(offset_of!(Patch, checksum_enable) == 96 && offset_of!(Patch, code) == 112);
};

impl Patch {
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        let block = |offset: usize| {
            Some(Block {
                offset: word(bytes, offset)?,
                size: word(bytes, offset + 4)?,
                page: word(bytes, offset + 8)?,
                index: word(bytes, offset + 12)?,
            })
        };
        let patch = Self {
            version: [
                word(bytes, 0)?,
                word(bytes, 4)?,
                word(bytes, 8)?,
                word(bytes, 12)?,
            ],
            patch_offset: word(bytes, 20)?,
            patch_size: word(bytes, 24)?,
            checksum: word(bytes, 28)?,
            tcpm: block(32)?,
            checksum_enable: block(96)?,
            code: block(112)?,
            ..Self::default()
        };
        section(
            bytes.len(),
            patch.checksum_enable.offset,
            patch.checksum_enable.size,
        )?;
        section(bytes.len(), patch.code.offset, patch.code.size)?;
        Some(patch)
    }
}

pub(crate) struct Tcpm {
    total: u32,
    remaining: u32,
    done: u32,
}

impl Tcpm {
    pub(crate) fn new(total: u32) -> Self {
        Self {
            total,
            remaining: total,
            done: 0,
        }
    }

    pub(crate) fn capacity(&self, page: u8) -> u32 {
        self.remaining.min(match page {
            9 | 10 => 0x8000,
            11 => 0x5000,
            _ => 0,
        })
    }

    pub(crate) fn take(
        &mut self,
        len: u32,
        offset: u32,
        allocation: usize,
    ) -> Option<Range<usize>> {
        let available = len.min(self.total.saturating_sub(self.done));
        let bytes = if available == 0 {
            0..0
        } else {
            section(allocation, offset.checked_add(self.done)?, available)?
        };
        self.done += len;
        Some(bytes)
    }

    pub(crate) fn end_page(&mut self) -> bool {
        // The stock loader subtracts cumulative progress, padding some final pages with zeroes.
        if self.done == self.total {
            return true;
        }
        self.remaining = self.remaining.wrapping_sub(self.done);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn chunk_count_addresses_and_offset_wrap() {
        let parts: Vec<_> = chunks(0x92ff, 1025).collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].bytes, 0..1024);
        assert_eq!(parts[1].bytes, 1024..1025);
        for (chunk, high) in parts.iter().zip([0x12, 0x16]) {
            assert_eq!(address(0x92ff, chunk.reg, Some(true)), [high, 0xff]);
            assert_eq!(address(0x92ff, chunk.reg, Some(false)), [high | 0x80, 0xff]);
            assert_eq!(address(0x92ff, chunk.reg, None), [high | 0x80, 0xff]);
        }
        assert_eq!(chunks(0, 0).count(), 0);
        let wrapped = chunks(0x12ff, 65537).last().unwrap();
        assert_eq!(wrapped.bytes, 0..1);
        assert_eq!(wrapped.reg, 0x12ff);
    }

    #[test]
    fn speed_and_last_unsigned_status() {
        assert_eq!(DEVICE_ID, 0xf0);
        assert_eq!(spi_speed(REV_L8, false, 3_000_000, 1_000_000), 3_000_000);
        assert_eq!(spi_speed(REV_L8, true, 3_000_000, 1_000_000), 1_000_000);
        assert_eq!(spi_speed(REV_L5, false, 3_000_000, 1_000_000), 1_000_000);
        assert_eq!(last_status([-5, 0].into_iter()), 0);
        assert_eq!(last_status([-5].into_iter()), 65531);
        assert_eq!(last_status([-12].into_iter()), 65524);
        assert_eq!(last_status([i2c_status(1, 2)].into_iter()), 65443);
        assert_eq!(
            last_status([i2c_status(-5, 1), i2c_status(1, 1)].into_iter()),
            0
        );
        assert_eq!(last_status(core::iter::empty()), 0);
        let mut transferred = Vec::new();
        let statuses = [-5, 0]
            .into_iter()
            .inspect(|status| transferred.push(*status));
        assert_eq!(last_status(statuses), 0);
        assert_eq!(transferred, [-5, 0]);
    }

    #[test]
    fn strict_timeout_wraps() {
        assert!(!expired(u32::MAX - 4, 5, 10));
        assert!(expired(u32::MAX - 4, 6, 10));
    }

    #[test]
    fn validates_outer_and_patch_ranges() {
        let mut image = [0; 24 + 132];
        assert!(outer_version(&image[..23]).is_none());
        assert!(payload(&image[..23]).is_none());
        put(&mut image, 0, 1);
        assert_eq!(outer_version(&image), Some([1, 0, 0, 0]));
        put(&mut image, 16, 25);
        put(&mut image, 20, 132);
        assert!(payload(&image).is_none());
        put(&mut image, 16, 24);
        let mut body = payload(&image).unwrap().to_vec();
        assert!(Patch::parse(&body[..127]).is_none());
        put(&mut body, 28, 0x12345678);
        put(&mut body, 96, u32::MAX);
        put(&mut body, 112, u32::MAX);
        assert_eq!(Patch::parse(&body).unwrap().checksum, 0x12345678);
        put(&mut body, 116, 1);
        assert!(Patch::parse(&body).is_none());
        put(&mut body, 112, 129);
        assert_eq!(Patch::parse(&body).unwrap().code.size, 1);
        assert_eq!(section(132, u32::MAX, 0), Some(0..0));
        assert_eq!(section(132, u32::MAX, 1), None);
    }

    #[test]
    fn tcpm_cumulative_subtraction_zero_pads_last_page() {
        let mut tcpm = Tcpm::new(86000);
        let mut written = 0;
        let mut available = 0;
        for page in 9..=11 {
            let mut remain = tcpm.capacity(page);
            while remain != 0 {
                let len = remain.min(COMMS_MAX);
                let range = tcpm.take(len, 128, 86128).unwrap();
                available += range.len();
                written += len;
                remain -= len;
            }
            assert!(!tcpm.end_page());
        }
        assert_eq!(available, 86000);
        assert_eq!(written, 86016);
        let mut tcpm = Tcpm::new(86000);
        assert!(tcpm.take(1, u32::MAX, 86128).is_none());
        assert_eq!(tcpm.capacity(12), 0);
    }
}

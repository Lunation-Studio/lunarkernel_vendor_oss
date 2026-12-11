// SPDX-License-Identifier: GPL-2.0-only

//! Native ioctl numbers and argument layouts.

use core::mem::{
    align_of,
    offset_of,
    size_of, //
};

pub(crate) const WRITE: u32 = 0x4008_7001;
pub(crate) const READ: u32 = 0xc008_7002;
pub(crate) const ROM_BOOT: u32 = 0x8008_7003;
pub(crate) const FW_LOAD: u32 = 0x0000_7004;
pub(crate) const WAIT_IRQ: u32 = 0x0000_7005;
pub(crate) const POWER: u32 = 0xc008_7006;
pub(crate) const VERSION: u32 = 0x8008_7007;
pub(crate) const GET_ERROR: u32 = 0x8008_7008;
pub(crate) const IRQ_OWNED: u32 = 0x8008_7009;
pub(crate) const SET_SPEED: u32 = 0x4008_700a;
pub(crate) const GET_REVID: u32 = 0x8008_700b;

const _: () = {
    assert!(size_of::<Comms>() == 16 && align_of::<Comms>() == 8);
    assert!(offset_of!(Comms, len) == 0 && offset_of!(Comms, index) == 2);
    assert!(offset_of!(Comms, reserved) == 4 && offset_of!(Comms, buffer) == 8);
    assert!(size_of::<Boot>() == 2 && align_of::<Boot>() == 1);
    assert!(offset_of!(Boot, booted) == 1);
    assert!(size_of::<Version>() == 8 && align_of::<Version>() == 2);
    assert!(offset_of!(Version, build) == 2 && offset_of!(Version, minor) == 4);
    assert!(offset_of!(Version, major) == 6);
    assert!(size_of::<Power>() == 8 && align_of::<Power>() == 4);
    assert!(offset_of!(Power, requested) == 4);
    assert!(size_of::<i32>() == 4 && size_of::<u32>() == 4 && size_of::<u8>() == 1);
    assert!(WRITE == 0x4008_7001 && READ == 0xc008_7002 && ROM_BOOT == 0x8008_7003);
    assert!(FW_LOAD == 0x7004 && WAIT_IRQ == 0x7005 && POWER == 0xc008_7006);
    assert!(VERSION == 0x8008_7007 && GET_ERROR == 0x8008_7008 && IRQ_OWNED == 0x8008_7009);
    assert!(SET_SPEED == 0x4008_700a && GET_REVID == 0x8008_700b);
};

#[repr(C, align(8))]
pub(crate) struct Comms {
    pub(crate) len: u16,
    pub(crate) index: u16,
    reserved: u32,
    pub(crate) buffer: u64,
}

impl Comms {
    pub(crate) fn decode(data: [u8; 16]) -> Self {
        let [len_lo, len_hi, index_lo, index_hi, r0, r1, r2, r3, p0, p1, p2, p3, p4, p5, p6, p7] =
            data;
        Self {
            len: u16::from_le_bytes([len_lo, len_hi]),
            index: u16::from_le_bytes([index_lo, index_hi]),
            reserved: u32::from_le_bytes([r0, r1, r2, r3]),
            buffer: u64::from_le_bytes([p0, p1, p2, p3, p4, p5, p6, p7]),
        }
    }
}

#[repr(C)]
pub(crate) struct Boot {
    pub(crate) revision: u8,
    pub(crate) booted: u8,
}

impl Boot {
    pub(crate) fn encode(self) -> [u8; 2] {
        [self.revision, self.booted]
    }
}

#[repr(C)]
pub(crate) struct Version {
    revision: u16,
    build: u16,
    minor: u16,
    major: u16,
}

impl Version {
    pub(crate) const STOCK: Self = Self {
        revision: 0,
        build: 0,
        minor: 3,
        major: 3,
    };

    pub(crate) fn encode(self) -> [u8; 8] {
        let [revision_lo, revision_hi] = self.revision.to_le_bytes();
        let [build_lo, build_hi] = self.build.to_le_bytes();
        let [minor_lo, minor_hi] = self.minor.to_le_bytes();
        let [major_lo, major_hi] = self.major.to_le_bytes();
        [
            revision_lo,
            revision_hi,
            build_lo,
            build_hi,
            minor_lo,
            minor_hi,
            major_lo,
            major_hi,
        ]
    }
}

#[repr(C)]
pub(crate) struct Power {
    pub(crate) previous: u32,
    pub(crate) requested: u32,
}

impl Power {
    pub(crate) fn decode(data: [u8; 8]) -> Self {
        let [old0, old1, old2, old3, new0, new1, new2, new3] = data;
        Self {
            previous: u32::from_le_bytes([old0, old1, old2, old3]),
            requested: u32::from_le_bytes([new0, new1, new2, new3]),
        }
    }

    pub(crate) fn encode(self) -> [u8; 8] {
        let [old0, old1, old2, old3] = self.previous.to_le_bytes();
        let [new0, new1, new2, new3] = self.requested.to_le_bytes();
        [old0, old1, old2, old3, new0, new1, new2, new3]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_layout_and_byte_order() {
        let comms = Comms::decode([1, 4, 0xff, 0x92, 0, 0, 0, 0, 0x34, 0x12, 0, 0, 0, 0, 0, 0]);
        assert_eq!(comms.len, 1025);
        assert_eq!(comms.index, 0x92ff);
        assert_eq!(comms.buffer, 0x1234);
        assert_eq!(
            Boot {
                revision: 12,
                booted: 1
            }
            .encode(),
            [12, 1]
        );
        assert_eq!(Version::STOCK.encode(), [0, 0, 0, 0, 3, 0, 3, 0]);
        let mut power = Power::decode([0, 0, 0, 0, 4, 0, 0, 0]);
        assert_eq!(power.requested, 4);
        power.previous = 3;
        assert_eq!(power.encode(), [3, 0, 0, 0, 4, 0, 0, 0]);
    }
}

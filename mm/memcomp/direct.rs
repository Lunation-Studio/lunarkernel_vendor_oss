// SPDX-License-Identifier: GPL-2.0-only

//! The direct swap paths, only with `CONFIG_LUNAR_MM_MEMCOMP_DIRECT`: where a swap I/O that
//! `ffi/direct.rs` takes from the swap core lands in the engine.

/// Where a swap I/O lands: its first slot, and its sector on the swap device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) first: usize,
    /// In 512-byte sectors from the start of the device, for messages.
    pub(crate) sector: u64,
}

impl Place {
    /// The place of an I/O at sector `sector` of the disk, for a device whose first sector on the
    /// disk is `start` (`get_start_sect()`, which the swap hooks add), with `page` bytes per
    /// slot. None if the I/O does not start on a slot. The slot comes from the disk sector, as on
    /// zram's bio path, which sees the sector after the partition remap (zram disks have no
    /// partitions, so `start` is 0 there).
    pub(crate) fn of(sector: u64, start: u64, page: usize) -> Option<Place> {
        let per_slot = (page >> 9) as u64;
        if per_slot == 0 || sector % per_slot != 0 {
            return None;
        }
        let first = usize::try_from(sector / per_slot).ok()?;
        let sector = sector.checked_sub(start)?;
        Some(Place { first, sector })
    }
}

#[cfg(test)]
mod tests {
    use super::Place;

    #[test]
    fn whole_disk() {
        assert_eq!(
            Place::of(0, 0, 4096),
            Some(Place {
                first: 0,
                sector: 0,
            })
        );
        assert_eq!(
            Place::of(24, 0, 4096),
            Some(Place {
                first: 3,
                sector: 24,
            })
        );
    }

    #[test]
    fn partition_offset() {
        assert_eq!(
            Place::of(2048 + 16, 2048, 4096),
            Some(Place {
                first: 258,
                sector: 16,
            })
        );
        assert_eq!(Place::of(8, 2048, 4096), None);
    }

    #[test]
    fn not_on_a_slot() {
        assert_eq!(Place::of(4, 0, 4096), None);
        assert_eq!(Place::of(7, 0, 4096), None);
        assert_eq!(Place::of(8, 0, 256), None);
    }
}

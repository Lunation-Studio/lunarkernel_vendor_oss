// SPDX-License-Identifier: GPL-2.0-only

//! Byte formatting shared by the WALT callbacks and their fixture.

use core::fmt::{
    self,
    Write, //
};

const BUFFER_SIZE: usize = 1024;

struct Snapshot<'a> {
    buffer: &'a mut [u8; BUFFER_SIZE],
    used: usize,
}

impl Write for Snapshot<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let len = text.len().min(BUFFER_SIZE - 1 - self.used);
        self.buffer[self.used..self.used + len].copy_from_slice(&text.as_bytes()[..len]);
        self.used += len;
        Ok(())
    }
}

pub(crate) fn read_counters<T>(
    total: u32,
    yields: impl Iterator<Item = u32>,
    copy: impl FnOnce(&[u8]) -> T,
) -> T {
    let mut buffer = [0; BUFFER_SIZE];
    let mut snapshot = Snapshot {
        buffer: &mut buffer,
        used: 0,
    };
    let _ = write!(
        snapshot,
        "walt_sched_yield_counter {total}\nwalt_yield_to_sleep_counter "
    );
    for counter in yields {
        let _ = write!(snapshot, "{counter} ");
    }
    let _ = writeln!(snapshot);
    copy(&snapshot.buffer[..snapshot.used])
}

pub(crate) fn read_smart_freq<T>(
    reasons: impl Iterator<Item = u32>,
    copy: impl FnOnce(&[u8]) -> T,
) -> T {
    let mut buffer = [0; BUFFER_SIZE];
    let mut snapshot = Snapshot {
        buffer: &mut buffer,
        used: 0,
    };
    for (cluster, reason) in reasons.enumerate() {
        let _ = writeln!(snapshot, "{cluster}: cluster_active_reason 0x{reason:x}");
    }
    copy(&snapshot.buffer[..snapshot.used])
}

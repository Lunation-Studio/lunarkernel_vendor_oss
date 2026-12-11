// SPDX-License-Identifier: GPL-2.0-only
//! The elevator attribute table of the settings and the tick conversions.

use lunar::prelude::*;

use super::{
    bindings,
    Ctx, //
};

struct Attrs;

impl lunar::sysfs::ElevatorAttrs for Attrs {
    fn show(
        elevator: &lunar::sysfs::Elevator,
        id: u32,
        output: &mut lunar::sysfs::SysfsBuf<'_>,
    ) -> Result<usize> {
        // SAFETY: Core pins the context and only registers this table for Ops.
        let settings = &unsafe { Ctx::from_sysfs(elevator) }.data().settings;
        let shown = settings.show(id as usize)?;
        output.write_fmt(format_args!("{}\n", shown))
    }

    fn store(elevator: &lunar::sysfs::Elevator, id: u32, bytes: &[u8]) -> Result<usize> {
        // SAFETY: The elevator sysfs pin retains this queue throughout store.
        let settings = &unsafe { Ctx::from_sysfs(elevator) }.data().settings;
        let input = lunar::parse::Input::new(bytes)?;
        let value = lunar::parse::kstrtoint(input.cstr(), 0)?;
        settings.store(id as usize, value)?;
        Ok(bytes.len())
    }
}

pub(crate) fn ticks(ms: i32) -> i32 {
    // SAFETY: The kernel accepts all unsigned milliseconds.
    unsafe { bindings::__msecs_to_jiffies(ms as u32) as i32 }
}

pub(crate) fn msecs(ticks: i32) -> i32 {
    // SAFETY: This mirrors stock's unsigned conversion and signed decimal display.
    unsafe { bindings::jiffies_to_msecs(ticks as _) as i32 }
}

pub(super) fn table() -> *mut bindings::elv_fs_entry {
    ATTRS.0.as_ptr().cast_mut()
}

lunar::elevator_attrs! {
    ATTRS: Attrs {
        symbol: cpq_attrs,
        read_expire {
            index: 0,
        },
        write_expire {
            index: 1,
        },
        writes_starved {
            index: 2,
        },
        front_merges {
            index: 3,
        },
        async_depth {
            index: 4,
        },
        fifo_batch {
            index: 5,
        },
        prio_aging_expire {
            index: 6,
        },
        fore_timeout {
            index: 7,
        },
        back_timeout {
            index: 8,
        },
        cpq_log {
            index: 9,
        },
        slice_idle {
            index: 10,
        },
        io_threshold {
            index: 11,
        },
    },
}

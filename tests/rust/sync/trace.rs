// SPDX-License-Identifier: GPL-2.0

//! Source-declared trace events with a cpumask word, scalar arrays, a dynamic string and an
//! event class. The build generates their `TRACE_EVENT` metadata into `lunar_sync.gen.h`.

use lunar::cpumask::{
    CpuId,
    Cpumask, //
};

lunar::trace_system! {
    name: lunar_sync,
}

// C: `__field(unsigned long, mask)` and `__field(unsigned int, low)`, assigned
// `cpumask_bits(mask)[0]` and `low ? cpumask_bits(low)[0] : 0`.
#[lunar::trace_event]
fn lunar_sync_mask(mask: &Cpumask, #[c_type = "unsigned int"] low: Option<&Cpumask>, cpu: i32) {
    "mask=%lx low=%x cpu=%d"
}

// C: `__array(u32, hist, 3)` and `__array(int, util, 2)`, copied with `memcpy`.
#[lunar::trace_event(print = r#""hist=%u %u %u util=%d %d total=%llu",
    __entry->hist[0], __entry->hist[1], __entry->hist[2],
    __entry->util[0], __entry->util[1], __entry->total"#)]
fn lunar_sync_hist(hist: &[u32; 3], util: &[i32; 2], total: u64) {}

// C: one `DECLARE_EVENT_CLASS` and a `DEFINE_EVENT` for each listed event.
#[lunar::trace_event(events(lunar_sync_enter, lunar_sync_exit))]
fn lunar_sync_step(#[c_type = "pid_t"] pid: i32, comm: &[u8; 16], step: &core::ffi::CStr) {
    "pid=%d comm=%s step=%s"
}

/// Emits each event once; tracing is off at load time, so this costs one static branch each.
pub(crate) fn emit() {
    let mut mask = Cpumask::new_zero();
    let cpu = CpuId::current();
    mask.set(cpu);
    lunar_sync_mask(&mask, None, cpu.as_u32() as i32);
    lunar_sync_mask(&mask, Some(&mask), cpu.as_u32() as i32);
    lunar_sync_hist(&[1, 2, 3], &[-1, 1], 6);
    let comm = b"lunar_sync\0\0\0\0\0\0";
    lunar_sync_enter(0, comm, c"init");
    lunar_sync_exit(0, comm, c"init");
}

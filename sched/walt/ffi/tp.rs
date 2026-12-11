// SPDX-License-Identifier: GPL-2.0-only

//! The dynamic trace switch's storage and proc handler, PMU registers, hotplug state and the C
//! trace events that the dynamic probes emit.

use core::ptr::addr_of;
use lunar::{
    bindings::ctl_table,
    cpu::PossibleCpu,
    error::Error,
    ffi::{
        c_char,
        c_void, //
    },
    module_param::Scalar,
    sched::RootDomain,
    sysctl::{
        Parser,
        Request, //
    },
    task::Task, //
};

use super::generated as c;

/// The PMCNTENSET/CLR bit of the cycle counter.
pub(crate) const CYCLE_COUNTER: u32 = c::WALT_TP_CYCLE_COUNTER;

/// The number of event counters that the switch probe samples.
pub(crate) const L1_COUNTERS: u32 = c::walt_tp_abi_WALT_TP_L1_CTRS as u32;

const SPAN_SIZE: usize = c::walt_tp_abi_WALT_TP_SPAN_SIZE as usize;

/// `/proc/sys/walt/sched_enable_tp` (C `unsigned int sysctl_sched_dynamic_tp_enable`).
#[no_mangle]
pub(crate) static mut sysctl_sched_dynamic_tp_enable: u32 = 0;

/// The value of `sched_enable_tp`.
pub(crate) fn enabled() -> u32 {
    // SAFETY: The storage is permanent and aligned; C and the proc parser access it as a scalar.
    unsafe { u32::read(addr_of!(sysctl_sched_dynamic_tp_enable)) }
}

/// The proc handler of `sched_enable_tp`.
///
/// # Safety
/// The proc core calls it with the arguments of a `proc_handler` for the table entry, whose
/// data is `sysctl_sched_dynamic_tp_enable` with bounds 0 and 1.
#[no_mangle]
pub(crate) unsafe extern "C" fn sched_dynamic_tp_handler(
    table: *const ctl_table,
    write: i32,
    buffer: *mut c_void,
    len: *mut usize,
    pos: *mut i64,
) -> i32 {
    let parser = Some(Parser::IntMinMax);
    // SAFETY: The proc core provides exclusive staging storage and the registered table
    // retains the int-sized data and bounds for the int parser, as C passed them.
    let mut request = unsafe { Request::from_raw(table, write, buffer, len, pos, parser) };
    crate::tp::sched_dynamic_tp_handler(&mut request).map_or_else(Error::to_errno, |()| 0)
}

/// Installs the hotplug state whose startup marks a CPU as just online (C
/// `cpuhp_setup_state_nocalls(CPUHP_AP_ONLINE_DYN, "tracectr_cpu_hotplug", ..., NULL)`).
pub(crate) fn cpuhp_setup() -> i32 {
    // SAFETY: Called from the proc handler, in process context, under its mutex.
    unsafe { c::walt_tp_cpuhp_setup() }
}

/// C `cpuhp_remove_state_nocalls(CPUHP_AP_ONLINE_DYN)`.
pub(crate) fn cpuhp_remove() {
    // SAFETY: Called from the proc handler, in process context, under its mutex.
    unsafe { c::walt_tp_cpuhp_remove() };
}

#[lunar::c_fn(tracectr_cpu_hotplug_coming_up)]
fn tracectr_cpu_hotplug_coming_up_rust(cpu: u32) -> i32 {
    if let Some(cpu) = PossibleCpu::new(cpu) {
        crate::tp::cpu_coming_up(cpu);
    }
    0
}

/// Whether `sched_switch_with_ctrs` is enabled (C `trace_sched_switch_with_ctrs_enabled()`).
pub(crate) fn ctrs_enabled() -> bool {
    // SAFETY: The helper tests the event's static key.
    unsafe { c::walt_tp_ctrs_enabled() }
}

/// C `sched_clock()`.
pub(crate) fn clock() -> u64 {
    // SAFETY: The scheduler clock can be read with interrupts disabled.
    unsafe { c::sched_clock() }
}

/// C `read_sysreg(pmcntenset_el0)`.
pub(crate) fn read_cntenset() -> u32 {
    // SAFETY: The switch probe runs with interrupts disabled on the CPU whose PMU it reads.
    unsafe { c::walt_tp_read_cntenset() }
}

/// C `write_sysreg(val, pmcntenclr_el0)`: stops the counters in `val`.
pub(crate) fn write_cntenclr(val: u32) {
    // SAFETY: The switch probe runs with interrupts disabled on the CPU whose PMU it changes.
    unsafe { c::walt_tp_write_cntenclr(val) };
}

/// C `write_sysreg(val, pmcntenset_el0)`: starts the counters in `val`.
pub(crate) fn write_cntenset(val: u32) {
    // SAFETY: The switch probe runs with interrupts disabled on the CPU whose PMU it changes.
    unsafe { c::walt_tp_write_cntenset(val) };
}

/// C `per_cpu(cntenset_val, cpu) = val`.
pub(crate) fn save_cntenset(cpu: PossibleCpu, val: u32) {
    // SAFETY: The per-CPU C storage of a possible CPU is permanent.
    unsafe { c::walt_tp_save_cntenset(cpu.id(), val) };
}

/// C `per_cpu(previous_ccnt, cpu) = read_sysreg(pmccntr_el0)`.
pub(crate) fn save_ccnt(cpu: PossibleCpu) {
    // SAFETY: The per-CPU C storage of a possible CPU is permanent; the probe runs on it.
    unsafe { c::walt_tp_save_ccnt(cpu.id()) };
}

/// C `write_sysreg(i, pmselr_el0); isb(); per_cpu(previous_l1_cnts[i], cpu) =
/// read_sysreg(pmxevcntr_el0)`.
pub(crate) fn save_l1(cpu: PossibleCpu, index: u32) {
    if index < L1_COUNTERS {
        // SAFETY: The index is within the per-CPU array of a possible CPU, which is permanent;
        // the probe runs on that CPU.
        unsafe { c::walt_tp_save_l1(cpu.id(), index) };
    }
}

/// C `trace_sched_switch_with_ctrs(preempt, prev, next)`.
pub(crate) fn trace_switch(preempt: bool, prev: &Task, next: &Task) {
    // SAFETY: perf_trace_counters.c defines the event, which reads both live tasks during the
    // call.
    lunar::c_trace!(unsafe {
        c::rust_do_trace_sched_switch_with_ctrs(preempt, prev.as_ptr(), next.as_ptr())
    });
}

/// C `trace_sched_switch_ctrs_cfg(cpu)`.
pub(crate) fn trace_config(cpu: PossibleCpu) {
    // SAFETY: perf_trace_counters.c defines the event, which takes a scalar.
    lunar::c_trace!(unsafe { c::rust_do_trace_sched_switch_ctrs_cfg(cpu.id() as i32) });
}

/// C `if (trace_sched_overutilized_enabled()) { char span[SPAN_SIZE];
/// cpumap_print_to_pagebuf(false, span, rd->span); trace_sched_overutilized(overutilized,
/// span); }`.
pub(crate) fn trace_overutilized(rd: &RootDomain, overutilized: bool) {
    // The span is printed only for an enabled event, also with CONFIG_LOCKDEP, where c_trace!
    // runs its block regardless.
    // SAFETY: The helper tests the event's static key.
    if !unsafe { c::walt_tp_overutilized_enabled() } {
        return;
    }
    // SAFETY: trace.c defines the event, which copies the string during the call; the buffer
    // has the size the C code gave it and the root domain stays allocated for the probe.
    lunar::c_trace!(unsafe {
        let mut span: [c_char; SPAN_SIZE] = [0; SPAN_SIZE];
        c::walt_tp_print_span(span.as_mut_ptr(), rd.span().as_raw());
        c::rust_do_trace_sched_overutilized(i32::from(overutilized), span.as_mut_ptr())
    });
}

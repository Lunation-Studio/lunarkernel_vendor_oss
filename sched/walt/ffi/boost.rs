// SPDX-License-Identifier: GPL-2.0-only

//! Scheduler boost's C-visible state, the proc handler of `sched_boost`, the boost data of task
//! groups and the C entry points.

use core::ptr::addr_of_mut;
use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicU32,
    Ordering::Relaxed, //
};
use lunar::{
    bindings::{
        ctl_table,
        task_group, //
    },
    error::Error,
    ffi::c_void,
    sysctl::{
        Parser,
        Request, //
    }, //
};

use super::generated as c;
use crate::boost::Group;

pub(crate) use super::sysctl::Cgroup;

pub(crate) const NO_BOOST: u32 = c::NO_BOOST;
pub(crate) const FULL_THROTTLE_BOOST: u32 = c::FULL_THROTTLE_BOOST;
pub(crate) const CONSERVATIVE_BOOST: u32 = c::CONSERVATIVE_BOOST;
pub(crate) const RESTRAINED_BOOST: u32 = c::RESTRAINED_BOOST;
pub(crate) const STORAGE_BOOST: u32 = c::STORAGE_BOOST;
pub(crate) const BALANCE_BOOST: u32 = c::BALANCE_BOOST;
pub(crate) const BALANCE_BOOST_DISABLE: i32 = c::BALANCE_BOOST_DISABLE;

/// The number of boost types, `NO_BOOST` included.
pub(crate) const BOOST_TYPES: usize = c::MAX_NUM_BOOST_TYPE as usize;

/// The SoC feature bit that lets top-app groups take the conservative boost.
pub(crate) const CONSERVATIVE_TOPAPP: usize =
    c::walt_boost_abi_WALT_BOOST_CONSERVATIVE_TOPAPP as usize;

/// The SoC feature bit that lets foreground groups take the conservative boost.
pub(crate) const CONSERVATIVE_FG: usize = c::walt_boost_abi_WALT_BOOST_CONSERVATIVE_FG as usize;

/// Where the effective boost type places boosted tasks (C `enum sched_boost_policy`).
#[derive(Clone, Copy)]
pub(crate) enum Policy {
    Off = c::sched_boost_policy_SCHED_BOOST_NONE as isize,
    OnBig = c::sched_boost_policy_SCHED_BOOST_ON_BIG as isize,
    OnAll = c::sched_boost_policy_SCHED_BOOST_ON_ALL as isize,
}

/// The effective boost type (C `unsigned int sched_boost_type`), which C reads without the boost
/// mutex.
#[no_mangle]
static mut sched_boost_type: u32 = 0;

/// The policy of the effective boost type (C `enum sched_boost_policy boost_policy`), which C
/// reads without the boost mutex.
#[no_mangle]
static mut boost_policy: c::sched_boost_policy = 0;

/// Whether WALT is not initialized yet (C `walt_disabled`).
pub(crate) fn disabled() -> bool {
    // SAFETY: The C flag is permanent and aligned; the initializer clears it once.
    unsafe { AtomicBool::from_ptr(addr_of_mut!(c::walt_disabled)) }.load(Relaxed)
}

/// The effective boost type.
pub(crate) fn boost_type() -> u32 {
    // SAFETY: The storage is permanent and aligned, and C reads it as a plain scalar.
    unsafe { AtomicU32::from_ptr(addr_of_mut!(sched_boost_type)) }.load(Relaxed)
}

/// Publishes the effective boost type; the caller holds the boost mutex.
pub(crate) fn set_boost_type(value: u32) {
    // SAFETY: The storage is permanent and aligned, and C reads it as a plain scalar.
    unsafe { AtomicU32::from_ptr(addr_of_mut!(sched_boost_type)) }.store(value, Relaxed);
}

/// Publishes the policy of the effective boost type; the caller holds the boost mutex.
pub(crate) fn set_policy(policy: Policy) {
    // SAFETY: The storage is permanent and aligned, and C reads it as a plain scalar.
    unsafe { AtomicI32::from_ptr(addr_of_mut!(boost_policy)) }.store(policy as i32, Relaxed);
}

/// C `soc_feat(feat)`.
pub(crate) fn soc_feat(feat: usize) -> bool {
    // SAFETY: The helper reads the SoC flags, which WALT's configuration sets.
    unsafe { c::walt_boost_soc_feat(feat) }
}

/// Whether the CPUs form clusters of different capacity (C `hmp_capable()`).
pub(crate) fn hmp_capable() -> bool {
    // SAFETY: The helper compares two cluster ids that WALT's topology setup stores.
    unsafe { c::walt_boost_hmp_capable() }
}

/// C `walt_enable_frequency_aggregation(enable)`.
pub(crate) fn frequency_aggregation(enable: bool) {
    // SAFETY: The helper stores one C flag.
    unsafe { c::walt_boost_frequency_aggregation(enable) };
}

/// Reports a change of the effective boost type to core/boost and returns `next` (C
/// `walt_lunar_boost_sched_boost(prev, next)`).
pub(crate) fn report(prev: u32, next: u32) -> u32 {
    // SAFETY: The helper takes plain values; the boost mutex serializes the reports.
    unsafe { c::walt_boost_report(prev, next) }
}

/// C `trace_sched_set_boost(type)`.
pub(crate) fn trace_set_boost(ty: i32) {
    // SAFETY: trace.c defines the event, which takes a scalar.
    lunar::c_trace!(unsafe { c::rust_do_trace_sched_set_boost(ty) });
}

/// Writes `group` into the WALT data of `tg`.
///
/// # Safety
/// `tg` is a live task group, whose vendor data holds its `struct walt_task_group`.
unsafe fn set_group(tg: *mut task_group, group: Group) {
    // SAFETY: The caller passes a live task group; the helper returns its vendor data, which
    // WALT owns and writes field by field as the C did.
    unsafe {
        let wtg = c::walt_boost_group(tg);
        (*wtg).colocate = group.colocate;
        (*wtg).sched_boost_enable = group.enable;
        (*wtg).group_type = group.kind as c::sched_cgroup_type;
    }
}

/// Sets up a task group of no particular kind.
///
/// # Safety
/// `tg` is a live task group.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_init_tg(tg: *mut task_group) {
    // SAFETY: The caller passes a live task group.
    unsafe { set_group(tg, Group::other()) };
}

/// Sets up a top-app task group.
///
/// # Safety
/// `tg` is a live task group.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_init_topapp_tg(tg: *mut task_group) {
    // SAFETY: The caller passes a live task group.
    unsafe { set_group(tg, Group::top_app()) };
}

/// Sets up a foreground task group.
///
/// # Safety
/// `tg` is a live task group.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_init_foreground_tg(tg: *mut task_group) {
    // SAFETY: The caller passes a live task group.
    unsafe { set_group(tg, Group::foreground()) };
}

/// Sets up a background task group.
///
/// # Safety
/// `tg` is a live task group.
#[no_mangle]
pub(crate) unsafe extern "C" fn walt_init_background_tg(tg: *mut task_group) {
    // SAFETY: The caller passes a live task group.
    unsafe { set_group(tg, Group::background()) };
}

/// The proc handler of `sched_boost`.
///
/// # Safety
/// The proc core calls it with the arguments of a `proc_handler` for the table entry, whose
/// data is `sysctl_sched_boost` with bounds -5 and 5.
#[no_mangle]
pub(crate) unsafe extern "C" fn sched_boost_handler(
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
    crate::boost::sched_boost_handler(&mut request).map_or_else(Error::to_errno, |()| 0)
}

/// Enters the default boost once WALT is initialized.
#[no_mangle]
pub(crate) extern "C" fn walt_boost_init() {
    crate::boost::start();
}

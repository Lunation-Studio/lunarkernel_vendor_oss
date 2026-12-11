// SPDX-License-Identifier: GPL-2.0

//! The memcg lifetime hooks, whose arguments are raw: the memcg is not set up yet in alloc, and
//! free also runs for an allocation that failed halfway.

use core::sync::atomic::Ordering;

use lunar::bindings::{
    cgroup_subsys_state,
    mem_cgroup, //
};

use crate::Counts;

#[lunar::hook(android_vh_mem_cgroup_alloc)]
pub(crate) fn mem_cgroup_alloc(c: &Counts, _memcg: *mut mem_cgroup) {
    c.alloc.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_mem_cgroup_free)]
pub(crate) fn mem_cgroup_free(c: &Counts, _memcg: *mut mem_cgroup) {
    c.free.fetch_add(1, Ordering::Relaxed);
}

#[lunar::hook(android_vh_mem_cgroup_css_online)]
pub(crate) fn mem_cgroup_css_online(
    c: &Counts,
    _css: *mut cgroup_subsys_state,
    _memcg: *mut mem_cgroup,
) {
    c.online.fetch_add(1, Ordering::Relaxed);
}

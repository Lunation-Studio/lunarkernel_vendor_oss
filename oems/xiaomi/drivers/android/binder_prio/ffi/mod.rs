// SPDX-License-Identifier: GPL-2.0-only

//! Typed Binder hook glue and fixed-size task-name snapshots.

#![allow(unsafe_code)]

use lunar::prelude::*;

mod layout {
    #![expect(
        unreachable_pub,
        reason = "the included bindgen output declares pub items in a private module"
    )]

    use lunar::bindings::bool_;

    include!("ffi_bindings.rs");
}

use layout::binder_prio_caller;

extern "C" {
    fn binder_prio_register() -> i32;
    fn binder_prio_unregister();
}

fn name(comm: &[u8; 16]) -> &[u8] {
    &comm[..comm
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(comm.len())]
}

#[no_mangle]
extern "C" fn binder_prio_tag(comm: *const [u8; 16]) -> u64 {
    // SAFETY: The C callback supplies a live, fully initialized comm snapshot.
    crate::tag(name(unsafe { &*comm }))
}

#[no_mangle]
extern "C" fn binder_prio_set(caller: *const binder_prio_caller) -> bool {
    // SAFETY: The C callback owns the snapshot and retains it for this call.
    let caller = unsafe { &*caller };
    crate::favor_caller(
        name(&caller.comm),
        name(&caller.leader),
        caller.has_target.then(|| name(&caller.target)),
        caller.main,
    )
}

#[no_mangle]
extern "C" fn binder_prio_trans(comm: *const [u8; 16]) -> bool {
    // SAFETY: The C callback supplies a live, fully initialized comm snapshot.
    name(unsafe { &*comm }).starts_with(crate::SF)
}

#[no_mangle]
extern "C" fn binder_prio_finish(caller: *const binder_prio_caller) -> bool {
    // SAFETY: The C callback owns the snapshot and retains it for this call.
    let caller = unsafe { &*caller };
    crate::async_route(
        name(&caller.leader),
        name(&caller.comm),
        name(&caller.target),
    )
}

pub(crate) struct Hooks;

impl Hooks {
    pub(crate) fn register() -> Result<Self> {
        // SAFETY: Only module init registers these hooks. The C helper rolls back on failure.
        lunar::error::to_result(unsafe { binder_prio_register() })?;
        Ok(Self)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: This guard owns all five callbacks. Unregister drains them before returning.
        unsafe { binder_prio_unregister() };
    }
}

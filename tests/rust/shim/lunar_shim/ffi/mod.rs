// SPDX-License-Identifier: GPL-2.0

#![allow(unsafe_code)]

use lunar::cgroup::MemCgroupRef;
use lunar::{
    mm::folio,
    prelude::*, //
};

use crate::common::ffi::{
    lunar_shim_anon_get,
    lunar_shim_anon_put,
    lunar_shim_memcg_get,
    lunar_shim_memcg_put, //
};

type ShimCallback = Option<unsafe extern "C" fn(i32) -> i32>;

// Keep the recorded indirect call in this handler rather than cloning it into its C bridge.
#[inline(never)]
/// Calls a C-compatible callback, for the recursive signature check.
///
/// # Safety
///
/// A non-null callback must remain callable with this prototype for this call.
#[lunar::export(c_header)]
unsafe fn lunar_shim_apply(callback: ShimCallback, value: i32) -> i32 {
    extern "C" fn callback_type(value: i32) -> i32 {
        value
    }
    // Retain a concrete target with the callback's exact C ABI, independently of the call.
    lunar::local_indirect!(lunar_shim_apply => callback_type);
    match callback {
        // SAFETY: the C caller supplies a valid callback with the declared prototype.
        Some(callback) => unsafe { callback(value) },
        None => -1,
    }
}

pub(super) fn test_memcg() {
    // SAFETY: fixture takes a live css reference before returning; Rust adds two and releases
    // both before the fixture's original reference is put. NULL is handled by the wrapper.
    unsafe {
        let raw = lunar_shim_memcg_get();
        let reference = MemCgroupRef::from_raw(raw);
        if let Some(reference) = reference {
            let cloned = reference.clone();
            pr_info!(
                "SHIM memcg reference={}\n",
                reference.as_ptr() == cloned.as_ptr()
            );
            drop(cloned);
            drop(reference);
        } else {
            pr_info!("SHIM memcg disabled\n");
        }
        lunar_shim_memcg_put(raw);
        pr_info!(
            "SHIM memcg null={}\n",
            MemCgroupRef::from_raw(core::ptr::null_mut()).is_none()
        );
    }
}

pub(super) fn test_folio() -> Result {
    let mut address = 0;
    // SAFETY: module init runs in insmod's process context. The fixture returns an owned
    // anonymous folio reference and mapping; both remain live until the paired put.
    unsafe {
        let raw = lunar_shim_anon_get(&mut address);
        if raw.is_null() {
            return Err(ENOMEM);
        }
        pr_info!(
            "SHIM folio anonymous nr_pages={} mapcount={}\n",
            folio::nr_pages(raw),
            folio::mapcount(raw)
        );
        lunar_shim_anon_put(raw, address);
    }
    Ok(())
}

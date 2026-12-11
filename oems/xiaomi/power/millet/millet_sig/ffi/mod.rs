// SPDX-License-Identifier: GPL-2.0
//! Signal dispatch and the C core callback boundary.
#![allow(unsafe_code)]

use core::ptr;
use core::sync::atomic::{
    AtomicI32,
    Ordering, //
};
use lunar::ffi::{
    c_int,
    c_void, //
};
use lunar::prelude::*;
use lunar::vendor_hook::Registration;

use crate::common::ffi::*;

use crate::common::ffi::binder_bindings::{
    ms_init,
    ms_send, //
};

pub(crate) struct Hook;

static LAST: AtomicI32 = AtomicI32::new(0);

static HOOK: Hook = Hook;

/// Signal dispatch retains the destination and supplies the ignored killer.
#[lunar::hook(android_vh_do_send_sig_info, symbol = millet_signal, abi)]
pub(crate) fn do_send_sig_info(_hook: &Hook, sig: i32, _killer: *mut Task, dst: *mut Task) {
    // The export below has the same body. Without a difference in the IR, LLVM folds the
    // two bridges into one symbol, and the build's signature check then finds no debug
    // entry for this bridge.
    core::hint::black_box(0u8);
    // SAFETY: do_send_sig_info retains dst across the synchronous tracepoint.
    unsafe { send_signal(sig, dst) };
}

#[lunar::export(c_header)]
unsafe fn millet_sig(_cookie: *mut c_void, sig: i32, _killer: *mut Task, dst: *mut Task) {
    // SAFETY: the foreign caller must retain any non-null dst through the exported call.
    unsafe { send_signal(sig, dst) };
}

pub(crate) fn register_hook() -> Result<Registration<do_send_sig_info::Hook>> {
    do_send_sig_info::register(&HOOK)
}

unsafe fn send_signal(sig: i32, dst: *mut Task) {
    if sig < 0 || sig > 15 || (0x8248u32 & (1u32 << sig)) == 0 {
        return;
    }
    if dst.is_null() {
        return;
    }
    let mut data = Data::zero();
    data.set_task(0, current_task());
    data.set_task(8, dst);
    data.pri[0] = sig as u64;
    // SAFETY: the signal callback or C export caller retains dst; the event is exclusive.
    unsafe { millet_sendmsg(1, dst, core::ptr::from_mut(&mut data).cast()) };
}

#[lunar::c_fn(ms_send)]
unsafe fn ms_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int {
    if task.is_null() || data.is_null() || sock.is_null() {
        pr_err!("signals_sendmsg input invalid\n");
        return -1;
    }
    // SAFETY: core supplies this callback with the exclusive event until it returns.
    let data = unsafe { &mut *data };
    // SAFETY: the signal hook or external send caller retains the live target.
    let (pid, uid) = unsafe { (tgid(task), uid(task)) };
    data.set_int(16, pid);
    data.uid = uid as i32;
    data.msg_type = 2;
    data.owner = 1;
    // SAFETY: the millet_sendmsg caller holds the task for the call.
    if !unsafe { frozen(task) } {
        return 0;
    }
    // SAFETY: core owns this correctly aligned native millet_sock until removal.
    let private = unsafe { (*sock).mods[1].private.load(Ordering::Acquire) };
    if private.is_null() {
        // Stock dereferenced NULL priv.
        return -1;
    }
    // Only the null test reads slot 1's private. Core never clears it on
    // unload, so after an unload and reload it still names the old module's
    // freed LAST until ms_init stores the new one, and ms_send is published
    // before that. This module's own LAST is what a current private names.
    // A single atomic exchange fixes the compare/store race. Preserve the
    // failed-send consumption, TGID 0 suppression, and A,A,B,A behaviour.
    if LAST.swap(pid, Ordering::Relaxed) == pid {
        return 0;
    }
    // SAFETY: the original callback retains task, event, and socket throughout this call.
    unsafe { millet_sendto_user(task, core::ptr::from_mut(data).cast(), sock.cast()) }
}

#[lunar::c_fn(ms_init)]
unsafe fn ms_init_rust(sock: *mut Sock) {
    // SAFETY: core supplies its live socket; LAST is resident while this module is loaded.
    unsafe { init_slot(sock, 1, 1, ptr::addr_of!(LAST).cast_mut().cast()) };
}

pub(crate) fn register() -> Result<SlotRegistration> {
    // SAFETY: the matching C trampolines remain live until this registration is drained.
    unsafe {
        SlotRegistration::new(
            1,
            ptr::null_mut(),
            ms_send as *mut c_void,
            ms_init as *mut c_void,
        )
    }
}

// SPDX-License-Identifier: GPL-2.0
//! Signal dispatch and the C core callback boundary.
#![allow(unsafe_code)]

use crate::ffi::*;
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

extern "C" {
    fn ms_send(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int;
    fn ms_init(sock: *mut Sock);
}

static LAST: AtomicI32 = AtomicI32::new(0);

pub(crate) struct Hook;

static HOOK: Hook = Hook;

lunar::vendor_hook! {
    /// Signal dispatch retains the destination and supplies the ignored killer.
    pub(crate) struct Signal: android_vh_do_send_sig_info as millet_signal(
        _hook: &Hook, sig: i32, _killer: *mut Task, dst: *mut Task,
    ) => signal;
}

fn signal(_hook: &Hook, sig: i32, _killer: *mut Task, dst: *mut Task) {
    // SAFETY: do_send_sig_info retains dst across the synchronous tracepoint.
    unsafe { send_signal(sig, dst) };
}

lunar::export! {
    unsafe fn millet_sig(_cookie: *mut c_void, sig: i32, _killer: *mut Task, dst: *mut Task) => exported_signal;
}

unsafe fn exported_signal(_cookie: *mut c_void, sig: i32, _killer: *mut Task, dst: *mut Task) {
    // SAFETY: the foreign caller must retain any non-null dst through the exported call.
    unsafe { send_signal(sig, dst) };
}

pub(crate) fn register_hook() -> Result<Registration<Signal>> {
    Registration::new_static(&HOOK)
}

unsafe fn send_signal(sig: i32, dst: *mut Task) {
    if sig < 0 || sig > 15 || (0x8248u32 & (1u32 << sig)) == 0 {
        return;
    }
    if dst.is_null() {
        return;
    }
    let mut data = Data::zero();
    data.set_task(0, current());
    data.set_task(8, dst);
    data.pri[0] = sig as u64;
    // SAFETY: the signal callback or C export caller retains dst; the event is exclusive.
    unsafe { millet_sendmsg(1, dst, &mut data) };
}

#[no_mangle]
unsafe extern "C" fn ms_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int {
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
    unsafe { millet_sendto_user(task, data, sock) }
}

#[no_mangle]
unsafe extern "C" fn ms_init_rust(sock: *mut Sock) {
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

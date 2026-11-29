// SPDX-License-Identifier: GPL-2.0
//! Core callback boundaries for the handshake relay.
#![allow(unsafe_code)]

use crate::ffi::*;
use core::ptr;
use lunar::ffi::c_void;
use lunar::prelude::*;

extern "C" {
    fn mh_send(task: *mut Task, data: *mut Data, sock: *mut Sock) -> i32;
    fn mh_init(sock: *mut Sock);
}

extern "C" fn receive(_payload: *mut c_void, _len: u32) {
    send_current(6, &mut Data::zero());
}

#[no_mangle]
unsafe extern "C" fn mh_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> i32 {
    if data.is_null() || sock.is_null() {
        pr_err!("hs_sendmsg input invalid\n");
        return -1;
    }
    // SAFETY: core lends the exclusive event and live routing socket until this callback returns.
    unsafe {
        (*data).msg_type = 2;
        (*data).owner = 6;
        millet_sendto_user(task, data, sock)
    }
}

#[no_mangle]
unsafe extern "C" fn mh_init_rust(sock: *mut Sock) {
    // SAFETY: core lends its live routing socket for initialization; no private storage is needed.
    unsafe { init_slot(sock, 6, 1, ptr::null_mut()) };
}

pub(crate) fn register() -> Result<SlotRegistration> {
    // SAFETY: these are exact C-ABI targets resident in the module owning the returned slot.
    unsafe {
        SlotRegistration::new(
            6,
            receive as *mut c_void,
            mh_send as *mut c_void,
            mh_init as *mut c_void,
        )
    }
}

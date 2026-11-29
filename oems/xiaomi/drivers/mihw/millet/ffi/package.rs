// SPDX-License-Identifier: GPL-2.0
//! Core ABI calls and blacklist mutation for the package provider.
#![allow(unsafe_code)]

use crate::ffi::*;
use core::ptr;
use core::sync::atomic::{
    AtomicI32,
    AtomicU32,
    Ordering, //
};
use lunar::ffi::{
    c_int,
    c_void, //
};
use lunar::netfilter::{
    Registration,
    Socket, //
};
use lunar::prelude::*;

use crate::Local;

static BLACK_LOCK: IrqLock = IrqLock::new();

extern "C" {
    static freezebinder_enable: AtomicI32;
    static core_black_pid_rec: [AtomicU32; 10];
    static core_black_uid_rec: [AtomicU32; 10];
    fn core_uid_hash_add(uid: u32) -> c_int;
    fn core_uid_hash_del(uid: u32) -> c_int;
    fn core_uid_hash_find(uid: u32) -> c_int;
    fn core_uid_hash_clear();
    fn uid_rec_hash_add(uid: u32) -> c_int;
    fn uid_rec_hash_del(uid: u32) -> c_int;
    fn uid_rec_hash_clear();
    fn uid_rec_hash_find_and_clear(uid: u32) -> c_int;
    fn mp_send(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int;
    fn mp_init(sock: *mut Sock);
}

fn enabled() -> c_int {
    // SAFETY: core owns the linked atomic scalar for the dependent module lifetime.
    unsafe { freezebinder_enable.load(Ordering::Relaxed) }
}

fn debug() -> bool {
    debug_value() != 0
}

fn clear_policy(reset: bool) {
    let _guard = reset.then(|| BLACK_LOCK.lock());
    // SAFETY: core owns the linked tables. It serializes UID operations, and BLACK_LOCK
    // protects writes to the shared blacklists during a full reset.
    unsafe {
        uid_rec_hash_clear();
        if reset {
            core_uid_hash_clear();
            for slot in Iterator::chain(core_black_pid_rec.iter(), &core_black_uid_rec) {
                slot.store(0, Ordering::Relaxed);
            }
            freezebinder_enable.store(0, Ordering::Relaxed);
        }
    }
}

unsafe fn find_and_clear_piduid_rust(srcuid: u32, src: *mut Task, dstuid: u32) -> c_int {
    if srcuid == 0 || enabled() == 0 {
        return 1;
    }
    // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
    if unsafe { core_uid_hash_find(dstuid) } != 0 {
        if debug() && !src.is_null() {
            pr_err!(
                "find_and_clear_piduid dstuid srcuid={} srcpid={}, dstuid={}\n",
                srcuid as i32,
                // SAFETY: the C caller lends the live non-null source task through this filter invocation.
                unsafe { pid(src) },
                dstuid as i32
            );
        }
        return 1;
    }
    // A NULL source would crash stock on the following pid read.
    if src.is_null() {
        return 0;
    }
    // SAFETY: the C caller lends the live non-null source task through this filter invocation.
    let pid = unsafe { pid(src) } as u32;
    let flags = BLACK_LOCK.lock();
    // SAFETY: core owns these linked atomic blacklist slots, and this module serializes updates.
    let pid_rejected = unsafe {
        core_black_pid_rec
            .iter()
            .any(|s| s.load(Ordering::Relaxed) == pid)
    };
    let realuid = srcuid % 100000;
    let low = realuid < uid_min();
    let uid_rejected = low
        // SAFETY: core owns these linked atomic blacklist slots, and this module serializes updates.
        && unsafe {
            core_black_uid_rec
                .iter()
                .any(|s| s.load(Ordering::Relaxed) == realuid)
        };
    drop(flags);
    // Zero slots intentionally participate, for both pid 0 and appId 0.
    if pid_rejected || uid_rejected {
        return 0;
    }
    if low {
        if debug() {
            pr_err!(
                "find_and_clear_piduid realuid srcuid={} srcpid={}, dstuid={}\n",
                srcuid as i32,
                pid as i32,
                dstuid as i32
            );
        }
        return 1;
    }
    // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
    let found = unsafe { core_uid_hash_find(srcuid) };
    if found != 0 && debug() {
        pr_err!(
            "find_and_clear_piduid srcuid srcuid={} srcpid={}, dstuid={}\n",
            srcuid as i32,
            pid as i32,
            dstuid as i32
        );
    }
    found
}

fn black_update(uid: u32, pid_list: bool, add: bool) {
    // SAFETY: core owns these linked atomic blacklist slots, and this module serializes updates.
    let slots = unsafe {
        if pid_list {
            &core_black_pid_rec
        } else {
            &core_black_uid_rec
        }
    };
    let flags = BLACK_LOCK.lock();
    let mut empty = None;
    let mut found = false;
    for (index, slot) in slots.iter().enumerate() {
        let old = slot.load(Ordering::Relaxed);
        if old == uid {
            found = true;
            if !add {
                slot.store(0, Ordering::Relaxed);
            }
            break;
        }
        if old == 0 && empty.is_none() {
            empty = Some(index);
        }
    }
    let full = add && !found && empty.is_none();
    if add && !found {
        if let Some(index) = empty {
            slots[index].store(uid, Ordering::Relaxed);
        }
    }
    drop(flags);
    if full {
        pr_err!("pkg_add_uid : add uid:{} failed (full)!\n", uid as i32);
    }
}

unsafe extern "C" fn receive(payload: *mut c_void, len: u32) {
    let payload = payload.cast::<Conf>();
    // Stock would dereference malformed input.
    if payload.is_null() || len < 80 {
        return;
    }
    // SAFETY: the core callback lends a complete and aligned Conf; this handler only reads it.
    let conf = unsafe { &*payload };
    let uid = conf.uid as u32;
    match conf.arg {
        1 => {
            // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
            let ret = unsafe { uid_rec_hash_add(uid) };
            if STOCK_OS3 && ret < 0 {
                pr_err!("pkg_add_uid : add uid:{} failed (full)!\n", uid as i32);
            }
        }
        2 => {
            // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
            unsafe { uid_rec_hash_del(uid) };
        }
        3 => clear_policy(STOCK_OS3),
        100 if uid == 111 => {
            set_enabled(1);
            let mut data = Data::zero();
            data.set_int(0, 111);
            if send_current(5, &mut data) < 0 {
                pr_err!("pkg_recv_hook : up report failed!\n");
            }
            pr_err!("freezebinder_enable={} : set!\n", enabled());
        }
        100 => {
            // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
            let ret = unsafe { core_uid_hash_add(uid) };
            if STOCK_OS3 && ret < 0 {
                pr_err!("pkg_add_uid : add uid:{} failed (full)!\n", uid as i32);
            } else if ret < 0 {
                pr_err!(
                    "pkg_recv_hook: core_uid_hash_add failed for uid {}, ret={}\n",
                    uid as i32,
                    ret
                );
            }
        }
        101 if uid == 111 => {
            set_enabled(0);
            pr_err!("freezebinder_enable={} : set!\n", enabled());
        }
        101 => {
            // SAFETY: the linked core table owns its storage and serializes this copied UID operation.
            unsafe { core_uid_hash_del(uid) };
        }
        102 => black_update(uid, true, true),
        103 => black_update(uid, true, false),
        104 => black_update(uid, false, true),
        105 => black_update(uid, false, false),
        _ => (),
    }
}

#[no_mangle]
unsafe extern "C" fn mp_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int {
    if task.is_null() || data.is_null() || sock.is_null() {
        pr_err!("pkg_sendmsg input invalid\n");
        return -1;
    }
    // SAFETY: core lends an exclusive initialized event and a live socket through this callback.
    unsafe {
        (*data).msg_type = 2;
        (*data).owner = 5;
        (*data).uid = (*data).int(0);
    }
    // SAFETY: core lends an exclusive initialized event and a live socket through this callback.
    unsafe { millet_sendto_user(task, data, sock) }
}

#[no_mangle]
unsafe extern "C" fn mp_init_rust(sock: *mut Sock) {
    // SAFETY: core supplies its live socket for this slot initializer.
    unsafe { init_slot(sock, 5, 5, ptr::null_mut()) };
}

lunar::export! {
    unsafe fn find_and_clear_piduid(srcuid: u32, src: *mut Task, dstuid: u32) -> i32 => find_and_clear_piduid_rust;
}

pub(crate) fn set_enabled(value: i32) {
    // SAFETY: the core provider owns this linked atomic scalar and outlives its module consumers.
    unsafe { freezebinder_enable.store(value, Ordering::Relaxed) };
}

pub(crate) fn register_hooks() -> Result<[Registration; 2]> {
    if STOCK_OS3 {
        clear_policy(false);
    }
    // SAFETY: MilletPkg retains the hooks in module state and drops them in process context
    // before unloading; a failure drops earlier registrations in the array initializer.
    unsafe {
        Ok([
            Registration::new::<Local<false>>()?,
            Registration::new::<Local<true>>()?,
        ])
    }
}

pub(crate) fn notify(uid: u32) -> bool {
    // SAFETY: the linked core owns the one-shot table and serializes this copied UID operation.
    if unsafe { uid_rec_hash_find_and_clear(uid) } == 0 {
        return true;
    }
    let mut data = Data::zero();
    data.set_int(0, uid as i32);
    send_current(5, &mut data) >= 0
}

pub(crate) fn request_listener<'a>(socket: &'a Socket<'_>) -> Option<Socket<'a>> {
    if KERNEL_6_18 {
        return socket.request_listener();
    }
    // SAFETY: ordinary requests pin the listener. The r73 compatibility path also
    // relies on the receive-side lifetime of a BPF-prefetched syncookie listener.
    // That lifetime remains unproven after NFQUEUE reinjection.
    unsafe { socket.request_listener_unchecked() }
}

pub(crate) fn register() -> Result<SlotRegistration> {
    // SAFETY: the provider owns these exact C-ABI callbacks until the slot is drained on drop.
    unsafe {
        SlotRegistration::new(
            5,
            receive as *mut c_void,
            mp_send as *mut c_void,
            mp_init as *mut c_void,
        )
    }
}

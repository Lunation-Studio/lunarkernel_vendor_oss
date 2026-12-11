// SPDX-License-Identifier: GPL-2.0
//! OEM callback entry contracts and core dispatch for Binder notifications.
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
use lunar::{
    bindings,
    prelude::*, //
};

use crate::common::ffi::*;

use crate::common::ffi::binder_bindings::{
    mb_init,
    mb_overflow,
    mb_query,
    mb_reply,
    mb_send,
    mb_stat_init,
    mb_stat_send,
    mb_transaction,
    mb_wait, //
};

lunar::import! {
    from: "oems/xiaomi/power/millet",
    static freezebinder_enable: AtomicI32;
    fn find_and_clear_piduid(uid: u32, src: *mut Task, dstuid: u32) -> c_int;
    fn millet_reset_isfrozen_pinned(
        uid: u32,
        pid: c_int,
        found: c_int,
        target: *mut c_void,
    ) -> c_int;
    fn query_binder_app_stat(uid: c_int);
    fn oem_register_binder_hook(set: *mut Oem);
    fn oem_unregister_binder_hook(set: *const Oem);
}

struct TaskRef(*mut Task);

impl TaskRef {
    unsafe fn acquire(task: *mut Task) -> Option<Self> {
        // SAFETY: the OEM caller retains the task allocation before inc-not-zero attempts to pin it.
        if unsafe { get(task) } {
            Some(Self(task))
        } else {
            None
        }
    }
}

impl Drop for TaskRef {
    fn drop(&mut self) {
        // SAFETY: this guard owns exactly one increment of the live task reference count.
        unsafe { put(self.0) };
    }
}

pub(crate) struct Installed {
    set: Oem,
    _query: SlotRegistration,
    _sender: SlotRegistration,
}

impl Installed {
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: these CFI-typed callbacks are owned by the dependent provider module.
        unsafe {
            let sender = SlotRegistration::new(
                2,
                ptr::null_mut(),
                mb_send as *mut c_void,
                mb_init as *mut c_void,
            )?;
            let query = SlotRegistration::new(
                3,
                receive as *mut c_void,
                mb_stat_send as *mut c_void,
                mb_stat_init as *mut c_void,
            )?;
            let mut set = Oem {
                threshold: 3,
                space: 131072,
                overflow: mb_overflow as *mut c_void,
                reply: mb_reply as *mut c_void,
                transaction: mb_transaction as *mut c_void,
                wait: mb_wait as *mut c_void,
                query: mb_query as *mut c_void,
            };
            oem_register_binder_hook(&mut set);
            Ok(Self {
                set,
                _query: query,
                _sender: sender,
            })
        }
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        // SAFETY: the provider owns this set, and both downstream slots stay present until drain.
        unsafe { oem_unregister_binder_hook(&self.set) };
    }
}

unsafe fn has_stack(task: *mut Task) -> bool {
    // SAFETY: the OEM callback caller retains the live destination task.
    unsafe {
        !ptr::addr_of!((*task.cast::<bindings::task_struct>()).stack)
            .read_volatile()
            .is_null()
    }
}

unsafe fn state_frozen(task: *mut Task) -> bool {
    // SAFETY: the caller retains task; this shared observation does not borrow the whole task_struct.
    unsafe {
        ptr::addr_of!((*task.cast::<bindings::task_struct>()).__state).read_volatile()
            & bindings::TASK_FROZEN
            != 0
    }
}

fn enabled() -> c_int {
    // SAFETY: the core module owns this linked atomic throughout the dependent module lifetime.
    unsafe { freezebinder_enable.load(Ordering::Relaxed) }
}

fn debug() -> bool {
    debug_value() != 0
}

fn event(dst: *mut Task, src: *mut Task, tid: i32, oneway: bool, code: i32, pri: u64) {
    let mut data = Data::zero();
    data.pri[0] = pri;
    data.set_task(0, src);
    data.set_task(8, dst);
    data.set_int(24, tid);
    data.private[32] = oneway as u8;
    data.set_int(36, code);
    // Both callers dispatch to slot 2, which this module registers before the OEM hooks and
    // keeps until they are gone; no other in-tree module replaces it. mb_send_rust returns 0 for an unfrozen destination before any
    // other side effect, so skipping that dispatch only saves the core's lock and clock reads.
    // SAFETY: the callback retains the forwarded task and the event is exclusive to this dispatch.
    unsafe {
        if frozen(dst) {
            millet_sendmsg(2, dst, core::ptr::from_mut(&mut data).cast());
        }
    }
}

fn mb_event(kind: c_int, dst: *mut Task, src: *mut Task, tid: c_int, oneway: bool, code: c_int) {
    // SAFETY: the OEM caller retains the task allocation before inc-not-zero attempts to pin it.
    let Some(_dst) = (unsafe { TaskRef::acquire(dst) }) else {
        return;
    };
    // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
    if kind != 0 && unsafe { uid(dst) > uid_min() } {
        return;
    }
    // SAFETY: the OEM caller retains the task allocation before inc-not-zero attempts to pin it.
    let Some(_src) = (unsafe { TaskRef::acquire(src) }) else {
        return;
    };
    // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
    if kind == 3 && unsafe { pid(dst) == pid(src) } {
        return;
    }
    event(dst, src, tid, oneway, code, kind as u64);
    // Drop source before destination, as stock (reverse local declaration order).
}

#[lunar::c_fn(mb_overflow)]
fn mb_overflow_rust(dst: *mut Task, src: *mut Task, tid: c_int, oneway: bool, code: c_int) {
    mb_event(0, dst, src, tid, oneway, code);
}

#[lunar::c_fn(mb_reply)]
fn mb_reply_rust(dst: *mut Task, src: *mut Task, tid: c_int, oneway: bool, code: c_int) {
    mb_event(1, dst, src, tid, oneway, code);
}

#[lunar::c_fn(mb_wait)]
fn mb_wait_rust(dst: *mut Task, src: *mut Task, tid: c_int, oneway: bool, code: c_int) {
    mb_event(3, dst, src, tid, oneway, code);
}

#[lunar::c_fn(mb_transaction)]
fn mb_transaction_rust(
    dst: *mut Task,
    src: *mut Task,
    tid: c_int,
    oneway: bool,
    code: c_int,
    target: *mut c_void,
) {
    // SAFETY: the transaction caller retains the live dst task; only its stack address is sampled.
    if dst.is_null() || !unsafe { has_stack(dst) } {
        return;
    }
    // Safety deviation: inc_not_zero replaces the stock check-then-get window.
    // SAFETY: the OEM caller retains the task allocation before inc-not-zero attempts to pin it.
    let Some(_dst) = (unsafe { TaskRef::acquire(dst) }) else {
        return;
    };
    // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
    if unsafe { uid(dst) <= uid_min() } {
        return;
    }
    // SAFETY: the OEM caller retains the task allocation before inc-not-zero attempts to pin it.
    let Some(_src) = (unsafe { TaskRef::acquire(src) }) else {
        return;
    };
    // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
    if unsafe { pid(dst) == pid(src) } {
        return;
    }
    // SAFETY: `_dst` holds a reference to the destination task.
    if unsafe { !frozen(dst) && state_frozen(dst) } {
        // SAFETY: `_dst` and `_src` hold references to both tasks.
        let (dst_uid, src_pid) = unsafe { (uid(dst), pid(src)) };
        pr_err!(
            "binder_trans_hook dst={} srcpid={}\n",
            dst_uid as i32,
            src_pid
        );
    }
    let mut found = 0;
    let mut result = 0;
    // SAFETY: `_dst` holds a reference to the destination task.
    if enabled() == 1 && !oneway && unsafe { frozen(dst) } {
        // SAFETY: `_dst` and `_src` hold references to both tasks, and
        // `target` is the binder hook's own argument.
        unsafe {
            found = find_and_clear_piduid(uid(src), src, uid(dst));
            result = millet_reset_isfrozen_pinned(uid(src), pid(dst), found, target);
        }
        if found != 0 && debug() && result == 1 {
            // SAFETY: `_dst` and `_src` hold references to both tasks.
            let (dst_uid, src_pid) = unsafe { (uid(dst), pid(src)) };
            pr_err!(
                "binder_trans_hook dst={} srcpid={} no is_frozen\n",
                dst_uid as i32,
                src_pid
            );
        }
    }
    let pri = if result == 2 || (result == 1 && found != 0) {
        4
    } else {
        2
    };
    event(dst, src, tid, oneway, code, pri);
}

#[lunar::c_fn(mb_send)]
unsafe fn mb_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int {
    if task.is_null() || data.is_null() || sock.is_null() {
        pr_err!("binder_sendmsg input invalid\n");
        return -1;
    }
    // SAFETY: the core callback receives exclusive initialized event storage.
    let data = unsafe { &mut *data };
    data.owner = 2;
    data.msg_type = 2;
    let src = data.task(0);
    let dst = data.task(8);
    if src.is_null() || dst.is_null() {
        // Stock crashes here.
        return -1;
    }
    // SAFETY: the millet_sendmsg caller holds both tasks for the call, as event() does.
    let (src_pid, src_uid, dst_pid, dst_uid) =
        // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
        unsafe { (pid(src), uid(src), pid(dst), uid(dst)) };
    data.set_int(20, src_pid);
    data.set_int(16, src_uid as i32);
    data.set_int(28, dst_pid);
    data.uid = dst_uid as i32;
    // SAFETY: the millet_sendmsg caller holds the task for the call.
    if !unsafe { frozen(task) } {
        return 0;
    }
    if enabled() != 0 && (data.pri[0] | 4) != 4 {
        // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
        let found = unsafe { find_and_clear_piduid(data.int(16) as u32, src, data.uid as u32) };
        if found == 0 {
            data.pri[0] = data.pri[0].wrapping_add(111);
        }
        if debug() {
            pr_err!(
                "bindersend found={} srcuid={} srcpid={} uid={} oneway={}\n",
                found,
                // SAFETY: the callback holds the referenced task, and the sampled credentials use RCU.
                unsafe { uid(src) } as i32,
                data.int(20),
                data.uid,
                data.private[32]
            );
        }
        if found == 0 && data.private[32] & 1 != 0 {
            return 0;
        }
    }
    // SAFETY: core lends an exclusive initialized event and a live socket through this callback.
    unsafe { millet_sendto_user(task, core::ptr::from_mut(data).cast(), sock.cast()) }
}

unsafe extern "C" fn receive(payload: *mut c_void, len: u32) {
    let payload = payload.cast::<Conf>();
    if !payload.is_null() && len >= 80 {
        // SAFETY: the core supplies a live aligned Conf containing the copied UID.
        unsafe { query_binder_app_stat((*payload).arg) };
    }
}

#[lunar::c_fn(mb_query)]
fn mb_query_rust(uid: c_int, task: *mut Task, tid: c_int, pid: c_int, reason: c_int) {
    let mut data = Data::zero();
    data.uid = uid;
    data.set_task(0, task);
    data.set_int(8, pid);
    data.set_int(12, tid);
    data.set_int(16, reason);
    // SAFETY: the callback retains the forwarded task and the event is exclusive to this dispatch.
    unsafe { millet_sendmsg(3, task, core::ptr::from_mut(&mut data).cast()) };
}

#[lunar::c_fn(mb_stat_send)]
unsafe fn mb_stat_send_rust(task: *mut Task, data: *mut Data, sock: *mut Sock) -> c_int {
    if task.is_null() || data.is_null() || sock.is_null() {
        pr_err!("binder_st_sendmsg input invalid\n");
        return -1;
    }
    // SAFETY: core lends an exclusive initialized event and a live socket through this callback.
    unsafe {
        (*data).owner = 3;
        (*data).msg_type = 2;
        millet_sendto_user(task, data.cast(), sock.cast())
    }
}

#[lunar::c_fn(mb_init)]
unsafe fn mb_init_rust(sock: *mut Sock) {
    // SAFETY: core lends the live routing socket to this initializer.
    unsafe { init_slot(sock, 2, 2, ptr::null_mut()) };
}

#[lunar::c_fn(mb_stat_init)]
unsafe fn mb_stat_init_rust(sock: *mut Sock) {
    // SAFETY: core lends the live routing socket to this initializer.
    unsafe { init_slot(sock, 3, 2, ptr::null_mut()) };
}

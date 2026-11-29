// SPDX-License-Identifier: GPL-2.0
//! Core routing state, C callback lifetimes and UID table storage.
#![allow(unsafe_code)]

use crate::ffi::*;
use crate::DEBUG;
use core::ptr;
use core::sync::atomic::{
    AtomicI32,
    AtomicPtr,
    AtomicU32,
    Ordering, //
};
use kernel::c_str;
use lunar::ffi::{
    c_int,
    c_void, //
};
use lunar::{
    bindings,
    netlink::{
        Allocation,
        Endpoint,
        Input,
        Message, //
    },
    prelude::*, //
};

extern "C" {
    static mut mc_callbacks: u8;
    fn mc_call_recv(callback: *mut c_void, conf: *mut Conf);
    fn mc_call_send(
        callback: *mut c_void,
        task: *mut Task,
        data: *mut Data,
        sock: *mut Sock,
    ) -> i32;
    fn mc_call_init(callback: *mut c_void, sock: *mut Sock);
}

static REG_LOCK: IrqLock = IrqLock::new();
static ENDPOINT: Endpoint = Endpoint::new(31, receive);

static SOCK: Sock = Sock::new();

#[no_mangle]
static freezebinder_enable: AtomicI32 = AtomicI32::new(0);

#[no_mangle]
static core_black_pid_rec: [AtomicU32; 10] = [const { AtomicU32::new(0) }; 10];

#[no_mangle]
static core_black_uid_rec: [AtomicU32; 10] = [const { AtomicU32::new(0) }; 10];

// C consumes these addresses only through the stock C ABI. This module
// initializes every lock once, rather than reinitializing a live stats lock.
fn socket_ptr() -> *mut Sock {
    ptr::addr_of!(SOCK).cast_mut()
}

fn valid(kind: c_int) -> bool {
    (1..=6).contains(&kind)
}

fn debug() -> bool {
    DEBUG.get() != 0
}

fn read_side() -> SrcuRead {
    // SAFETY: C statically initializes the SRCU domain for this module's whole lifetime.
    unsafe { SrcuRead::lock(ptr::addr_of_mut!(mc_callbacks).cast()) }
}

fn drain() {
    // SAFETY: the publication lock is released and teardown is outside a read-side section.
    unsafe { bindings::synchronize_srcu(ptr::addr_of_mut!(mc_callbacks).cast()) };
}

fn now_ns() -> u64 {
    // SAFETY: the monotonic clock can be sampled without a caller-held lock.
    unsafe { bindings::ktime_get() as u64 }
}

fn register_millet_hook_rust(
    kind: c_int,
    recv: Option<RecvHook>,
    send: Option<SendHook>,
    init: Option<InitHook>,
) -> c_int {
    if !valid(kind) {
        pr_err!("register_millet_hook: type is invalid! {}\n", kind);
        return -1;
    }
    let recv = recv.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let send = send.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let init = init.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let slot = &SOCK.mods[kind as usize];
    // Preserve stock's ordered partial update on a duplicate, but serialize
    // it with all other publishers and callback snapshots (race fix).
    let flags = REG_LOCK.lock();
    let ret = if !slot.init.load(Ordering::Relaxed).is_null() {
        pr_err!("register_millet_hook: init has been registered {}\n", kind);
        -1
    } else {
        slot.init.store(init, Ordering::Relaxed);
        if !slot.recv.load(Ordering::Relaxed).is_null() {
            pr_err!(
                "register_millet_hook: recv_from has been registered {}\n",
                kind
            );
            -1
        } else {
            slot.recv.store(recv, Ordering::Relaxed);
            if !slot.send.load(Ordering::Relaxed).is_null() {
                pr_err!(
                    "register_millet_hook: send_to has been registered {}\n",
                    kind
                );
                -1
            } else {
                slot.send.store(send, Ordering::Relaxed);
                0
            }
        }
    };
    drop(flags);
    if ret == 0 && debug() {
        pr_info!("type {} register hook\n", kind);
        // SAFETY: dump_stack takes no pointers and accepts atomic callers.
        unsafe { bindings::dump_stack() };
    }
    ret
}

fn unregister_millet_hook_rust(kind: c_int) -> c_int {
    if !valid(kind) {
        pr_err!("unregister_millet_hook: type is invalid! {}\n", kind);
        return -1;
    }
    let slot = &SOCK.mods[kind as usize];
    let flags = REG_LOCK.lock();
    slot.send.store(ptr::null_mut(), Ordering::Relaxed);
    slot.init.store(ptr::null_mut(), Ordering::Relaxed);
    slot.recv.store(ptr::null_mut(), Ordering::Relaxed);
    drop(flags);
    drain();
    // As stock: leave ports, routing, has_init, priv, name and stats alone.
    0
}

/// Failed registrations can have installed an init/recv pointer before
/// discovering an occupied later field. Remove only this provider's pointers
/// on rollback; don't erase another provider's preexisting callbacks.
fn millet_remove_hooks_rust(
    kind: c_int,
    recv: Option<RecvHook>,
    send: Option<SendHook>,
    init: Option<InitHook>,
) {
    if !valid(kind) {
        return;
    }
    let recv = recv.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let send = send.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let init = init.map_or(ptr::null_mut(), |callback| callback as *mut c_void);
    let slot = &SOCK.mods[kind as usize];
    let flags = REG_LOCK.lock();
    for (field, candidate) in [(&slot.recv, recv), (&slot.send, send), (&slot.init, init)] {
        if !candidate.is_null() && field.load(Ordering::Relaxed) == candidate {
            field.store(ptr::null_mut(), Ordering::Relaxed);
        }
    }
    drop(flags);
    drain();
}

fn init_millet_subsystem_rust(kind: c_int) -> c_int {
    if !valid(kind) {
        pr_err!("init_millet_subsystem: type is invalid! {}\n", kind);
        return -1;
    }
    let _read = read_side();
    let slot = &SOCK.mods[kind as usize];
    slot.port.store(0, Ordering::Relaxed);
    slot.loop_init.store(0, Ordering::Release);
    let flags = REG_LOCK.lock();
    let init = slot.init.load(Ordering::Relaxed);
    drop(flags);
    if !init.is_null() {
        // SAFETY: this SRCU snapshot retains the typed C initializer and lends the static socket.
        unsafe { mc_call_init(init, socket_ptr()) };
    }
    let flags = REG_LOCK.lock();
    let _flags = flags;
    let name = NAMES[kind as usize].as_bytes();
    // SAFETY: name is at most 11 bytes; all name readers hold reg_lock.
    unsafe {
        let destination = &mut *slot.name.get();
        destination[..name.len()].copy_from_slice(name);
        destination[name.len()] = 0;
    }
    0
}

unsafe fn millet_sendmsg_rust(kind: u32, task: *mut Task, data: *mut millet_data) -> c_int {
    let kind = kind as c_int;
    if !valid(kind) {
        pr_err!("wrong type valid {}\n", kind);
        return -1;
    }
    let _read = read_side();
    let slot = &SOCK.mods[kind as usize];
    let flags = REG_LOCK.lock();
    let send = slot.send.load(Ordering::Relaxed);
    drop(flags);
    if send.is_null() {
        pr_err!("mod {} send_to interface is NULL\n", kind);
        return -1;
    }
    let start = now_ns() / 1000;
    // Fix stock's check/reload race: use this one SRCU-protected callback.
    // SAFETY: SRCU pins the snapshot; the caller supplies live task and exclusive event when non-null.
    let ret = unsafe { mc_call_send(send, task, data.cast(), socket_ptr()) };
    if slot.has_init.load(Ordering::Acquire) != 0 {
        let _flags = slot.lock.lock();
        let end = now_ns() / 1000;
        // SAFETY: this slot lock serializes all reads and writes of the statistics.
        unsafe {
            let stat = &mut *slot.stat.get();
            if ret < 0 {
                stat.fail = stat.fail.wrapping_add(1);
            }
            if ret > 0 {
                stat.suc = stat.suc.wrapping_add(1);
            }
            stat.runtime = stat.runtime.wrapping_add(end.wrapping_sub(start));
        }
    }
    ret
}

unsafe fn millet_sendto_user_rust(
    _task: *mut Task,
    data: *mut millet_data,
    sock: *mut millet_sock,
) -> i32 {
    if data.is_null() || sock.is_null() {
        return -1;
    }
    // SAFETY: the C ABI borrows an initialized event and its core-owned socket for the call.
    let (data, sock) = unsafe { (&*data.cast::<Data>(), &*sock.cast::<Sock>()) };
    // SAFETY: the caller also retains any foreign netlink socket stored in sock.
    unsafe { send_to_user(data, sock) }
}

/// # Safety
/// A foreign `Sock` must retain the netlink socket in its `socket` field for this call.
unsafe fn send_to_user(data: &Data, sock: &Sock) -> i32 {
    if !(1..=3).contains(&data.msg_type) {
        pr_err!(
            "millet_sendto_user:msg or  msg type is invalid! {}\n",
            data.msg_type
        );
        return -1;
    }
    let mut copy = *data;
    copy.src_port = KERNEL_MAGIC;
    copy.dst_port = USER_MAGIC;
    let Ok(mut packet) = Message::new(core::mem::size_of::<Data>(), 0, 0, 0, 0, Allocation::Atomic)
    else {
        pr_err!("millet_sendto_user alloc_skb failed! {}\n", data.owner);
        return -1;
    };
    if !(0..=6).contains(&data.owner) {
        return -1;
    }
    let route = sock.mods[data.owner as usize]
        .monitor
        .load(Ordering::Relaxed);
    let monitor = if valid(route) { route } else { data.owner };
    let slot = &sock.mods[monitor as usize];
    if slot.has_init.load(Ordering::Acquire) == 0 {
        return -1;
    }
    if slot.loop_init.load(Ordering::Acquire) == 0 {
        if debug() {
            pr_info!("monitor {} no hand shake!!", monitor);
        }
        return -1;
    }
    let address = sock.socket.load(Ordering::Acquire);
    if address.is_null() {
        return -1;
    }
    let mut timestamp = bindings::timespec64 {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the exclusive timespec is a writable output for the monotonic clock.
    unsafe { bindings::ktime_get_ts64(&mut timestamp) };
    copy.monitor = monitor;
    copy.sec = timestamp.tv_sec as u64;
    copy.nsec = timestamp.tv_nsec as i64;
    // SAFETY: Data has explicit padding and no uninitialized bytes. The owned packet has this size.
    packet.payload_mut().copy_from_slice(unsafe {
        core::slice::from_raw_parts(ptr::from_ref(&copy).cast(), core::mem::size_of::<Data>())
    });
    if debug() {
        pr_info!("-----up-report msg-head dump-----\n");
        pr_info!("up msg: {}\n", copy.msg_type);
        pr_info!("up type: {}\n", copy.owner);
        pr_info!("up src_port: 0x{}\n", copy.src_port);
        pr_info!("up dest_port: 0x{}\n", copy.dst_port);
        pr_info!("up uid: {}\n", copy.uid);
        if copy.owner == 1 {
            pr_info!("up sig: 0x{}\n", copy.pri[0]);
        }
    }
    let port = slot.port.load(Ordering::Relaxed) as u32;
    let ret = if ptr::eq(sock, &SOCK) {
        ENDPOINT.unicast_matching(packet, port, address)
    } else {
        // SAFETY: a caller-supplied millet_sock must retain its netlink socket for this call.
        unsafe { packet.unicast_from_raw(address, port) }
    };
    if debug() {
        match ret {
            Ok(_) => pr_info!("nlmsg_unicast snd msg success to {}\n", port as i32),
            Err(error) => pr_err!(
                "nlmsg_unicast failed! millet_sendto_user errno {}\n",
                error.to_errno()
            ),
        }
    }
    if ret.is_err() {
        -1
    } else {
        0
    }
}

fn dump_recv(conf: &Conf) {
    if debug() {
        pr_info!("-----recv msg from user-----\n");
        pr_info!("msg: {}\n", conf.msg_type);
        pr_info!("type: {}\n", conf.owner);
        pr_info!("src_port: 0x{}\n", conf.src_port);
        pr_info!("dest_port: 0x{}\n", conf.dst_port);
    }
}

fn receive(input: Input<'_>) {
    let uid = input.uid();
    if uid > 1000 {
        pr_err!("uid: {}, permission denied\n", uid as i32);
        return;
    }
    if debug() {
        pr_err!("kernel millet receive msg now\n");
    }
    let actual = input.len();
    let mut hdr = [0u8; 16];
    if actual < 16 {
        pr_err!("msg len is invalid\n");
        return;
    }
    let _ = input.copy_into(0, &mut hdr);
    let declared = u32::from_ne_bytes(hdr[..4].try_into().unwrap());
    let port = u32::from_ne_bytes(hdr[12..].try_into().unwrap());
    if declared < 96 {
        pr_err!("msg len err {} need 96\n", declared);
        return;
    }
    let mut storage = core::mem::MaybeUninit::<Conf>::zeroed();
    // SAFETY: zeroed storage provides initialized bytes and is exclusive until the copy ends.
    let payload = unsafe {
        core::slice::from_raw_parts_mut(storage.as_mut_ptr().cast(), core::mem::size_of::<Conf>())
    };
    if declared > actual || input.copy_into(16, payload).is_err() {
        pr_err!("msg len is invalid\n");
        return;
    }
    // SAFETY: exactly the complete Conf was copied; each wire field accepts all bit patterns.
    let mut conf = unsafe { storage.assume_init() };
    let request = &conf;
    if request.src_port != USER_MAGIC {
        if debug() {
            pr_err!(
                "src_port {} invalid! from {} need len {} len 96\n",
                request.src_port,
                port as i32,
                declared as i32
            );
            pr_err!("-------invalid msg dump------");
            pr_err!("**current pid {}****\n", lunar::task::current_pid());
            dump_recv(request);
        }
        return;
    }
    if request.dst_port != KERNEL_MAGIC {
        pr_err!("dst_port is {} not kernel!\n", request.dst_port);
        return;
    }
    if !valid(request.owner) {
        pr_err!("mod {} is not valid!\n", request.owner);
        return;
    }
    let _read = read_side();
    let slot = &SOCK.mods[request.owner as usize];
    match request.msg_type {
        1 => {
            let mut event = Data::zero();
            event.owner = request.owner;
            event.msg_type = 1;
            // Deliberately use the header pid, not NETLINK_CB(skb).portid.
            slot.port.store(port as i32, Ordering::Relaxed);
            slot.loop_init.store(1, Ordering::Release);
            dump_recv(request);
            // SAFETY: the endpoint's read-side guard retains its own socket through the send.
            unsafe { send_to_user(&event, &SOCK) };
        }
        3 => {
            let flags = REG_LOCK.lock();
            let recv = slot.recv.load(Ordering::Relaxed);
            drop(flags);
            if !recv.is_null() {
                // SAFETY: SRCU retains the receiver, which gets writable aligned Conf storage.
                unsafe { mc_call_recv(recv, &mut conf) };
            }
            // The callback may write the message through its mutable pointer,
            // so `request` ends before the call and the dump borrows afresh.
            dump_recv(&conf);
        }
        _ => pr_err!("msg type is valid {}\n", request.msg_type),
    }
}

// Exactly 24 bytes as stock; allocation is outside the IRQ-disabled table lock.
#[repr(C)]
struct Node {
    uid: u32,
    next: *mut Node,
    reserved: usize,
}

struct Uids {
    lock: IrqLock,
    buckets: [AtomicPtr<Node>; 64],
    /// Linked node count, written under `lock` and read locklessly by `is_empty`.
    count: AtomicU32,
}

impl Uids {
    const fn new() -> Self {
        Self {
            lock: IrqLock::new(),
            buckets: [const { AtomicPtr::new(ptr::null_mut()) }; 64],
            count: AtomicU32::new(0),
        }
    }

    fn bucket(uid: u32) -> usize {
        (uid.wrapping_mul(0x61c8_8647) >> 26) as usize
    }

    fn find_locked(&self, uid: u32, _guard: &IrqLockGuard<'_>) -> bool {
        let mut node = self.buckets[Self::bucket(uid)].load(Ordering::Relaxed);
        // SAFETY: every non-null linked node is retained by this table's lock.
        unsafe {
            while !node.is_null() {
                if (*node).uid == uid {
                    return true;
                }
                node = (*node).next;
            }
        }
        false
    }

    fn find(&self, uid: u32) -> i32 {
        if uid == 0 {
            return 0;
        }
        i32::from(self.find_locked(uid, &self.lock.lock()))
    }

    fn add(&self, uid: u32) -> i32 {
        if uid == 0 {
            return EINVAL.to_errno();
        }
        if self.find(uid) != 0 {
            return 0;
        }
        let Ok(mut node) = KBox::new(
            Node {
                uid,
                next: ptr::null_mut(),
                reserved: 0,
            },
            GFP_KERNEL,
        ) else {
            return ENOMEM.to_errno();
        };
        let guard = self.lock.lock();
        if !self.find_locked(uid, &guard) {
            let bucket = &self.buckets[Self::bucket(uid)];
            node.next = bucket.load(Ordering::Relaxed);
            bucket.store(KBox::into_raw(node), Ordering::Relaxed);
            let count = self.count.load(Ordering::Relaxed);
            self.count.store(count + 1, Ordering::Release);
        }
        0
    }

    fn remove(&self, uid: u32) -> bool {
        let guard = self.lock.lock();
        let bucket = &self.buckets[Self::bucket(uid)];
        let mut node = bucket.load(Ordering::Relaxed);
        let mut prev: *mut Node = ptr::null_mut();
        // SAFETY: the table's lock retains both nodes and serializes link updates.
        unsafe {
            while !node.is_null() && (*node).uid != uid {
                prev = node;
                node = (*node).next;
            }
            if !node.is_null() {
                if prev.is_null() {
                    bucket.store((*node).next, Ordering::Relaxed);
                } else {
                    (*prev).next = (*node).next;
                }
                let count = self.count.load(Ordering::Relaxed);
                self.count.store(count - 1, Ordering::Release);
            }
        }
        drop(guard);
        if node.is_null() {
            return false;
        }
        // SAFETY: the unlinked allocation uniquely belongs to this caller.
        drop(unsafe { KBox::from_raw(node) });
        true
    }

    fn clear(&self) {
        let mut detached = [ptr::null_mut(); 64];
        let guard = self.lock.lock();
        for (head, bucket) in detached.iter_mut().zip(&self.buckets) {
            *head = bucket.swap(ptr::null_mut(), Ordering::Relaxed);
        }
        self.count.store(0, Ordering::Release);
        drop(guard);
        // SAFETY: every detached list is exclusively owned; each node is freed exactly once.
        unsafe {
            for mut head in detached {
                while !head.is_null() {
                    let node = KBox::from_raw(head);
                    head = node.next;
                }
            }
        }
    }

    fn keys(&self) -> ([u32; 128], usize) {
        let _guard = self.lock.lock();
        let mut keys = [0; 128];
        let mut count = 0;
        // SAFETY: the lock retains linked nodes until after this snapshot is copied out.
        unsafe {
            for bucket in &self.buckets {
                let mut node = bucket.load(Ordering::Relaxed);
                while !node.is_null() {
                    if count < keys.len() {
                        keys[count] = (*node).uid;
                        count += 1;
                    }
                    node = (*node).next;
                }
            }
        }
        (keys, count)
    }
}

struct UidSlots<const LEN: usize> {
    lock: IrqLock,
    slots: [AtomicU32; LEN],
    /// Non-zero slot count, written under `lock` and read locklessly by `is_empty`.
    count: AtomicU32,
}

impl<const LEN: usize> UidSlots<LEN> {
    const fn new() -> Self {
        Self {
            lock: IrqLock::new(),
            slots: [const { AtomicU32::new(0) }; LEN],
            count: AtomicU32::new(0),
        }
    }

    fn find(&self, uid: u32) -> i32 {
        let _guard = self.lock.lock();
        i32::from(
            self.slots
                .iter()
                .any(|slot| slot.load(Ordering::Relaxed) == uid),
        )
    }

    fn add(&self, uid: u32) -> i32 {
        let _guard = self.lock.lock();
        let mut empty = None;
        for slot in &self.slots {
            let current = slot.load(Ordering::Relaxed);
            if current == 0 && empty.is_none() {
                empty = Some(slot);
            } else if current == uid {
                return 0;
            }
        }
        if let Some(slot) = empty {
            slot.store(uid, Ordering::Relaxed);
            if uid != 0 {
                let count = self.count.load(Ordering::Relaxed);
                self.count.store(count + 1, Ordering::Release);
            }
            0
        } else {
            ENOSPC.to_errno()
        }
    }

    fn remove(&self, uid: u32) -> bool {
        let _guard = self.lock.lock();
        for slot in &self.slots {
            if slot.load(Ordering::Relaxed) == uid {
                slot.store(0, Ordering::Relaxed);
                // uid 0 matches an empty slot, which was never counted.
                if uid != 0 {
                    let count = self.count.load(Ordering::Relaxed);
                    self.count.store(count - 1, Ordering::Release);
                }
                return true;
            }
        }
        false
    }

    fn clear(&self) {
        let _guard = self.lock.lock();
        for slot in &self.slots {
            slot.store(0, Ordering::Relaxed);
        }
        self.count.store(0, Ordering::Release);
    }

    fn keys(&self) -> ([u32; 128], usize) {
        let _guard = self.lock.lock();
        let mut keys = [0; 128];
        let slots = self
            .slots
            .iter()
            .map(|slot| slot.load(Ordering::Relaxed))
            .filter(|&uid| uid != 0);
        let mut count = 0;
        for (key, uid) in keys.iter_mut().zip(slots) {
            *key = uid;
            count += 1;
        }
        (keys, count)
    }
}

enum UidTable<const LEN: usize> {
    Hash(Uids),
    Slots(UidSlots<LEN>),
}

static CORE_UIDS: UidTable<74> = UidTable::new();
static ONCE_UIDS: UidTable<64> = UidTable::new();

impl<const LEN: usize> UidTable<LEN> {
    const fn new() -> Self {
        if STOCK_OS3 {
            Self::Slots(UidSlots::new())
        } else {
            Self::Hash(Uids::new())
        }
    }

    fn find(&self, uid: u32) -> i32 {
        match self {
            Self::Hash(table) => table.find(uid),
            Self::Slots(table) => table.find(uid),
        }
    }

    fn add(&self, uid: u32) -> i32 {
        match self {
            Self::Hash(table) => table.add(uid),
            Self::Slots(table) => table.add(uid),
        }
    }

    /// Lockless emptiness hint; a racing insert is ordered after the caller's lookup.
    fn is_empty(&self) -> bool {
        let count = match self {
            Self::Hash(table) => &table.count,
            Self::Slots(table) => &table.count,
        };
        count.load(Ordering::Acquire) == 0
    }

    fn remove(&self, uid: u32) -> bool {
        match self {
            Self::Hash(table) => table.remove(uid),
            Self::Slots(table) => table.remove(uid),
        }
    }

    fn clear(&self) {
        match self {
            Self::Hash(table) => table.clear(),
            Self::Slots(table) => table.clear(),
        }
    }

    fn keys(&self) -> ([u32; 128], usize) {
        match self {
            Self::Hash(table) => table.keys(),
            Self::Slots(table) => table.keys(),
        }
    }
}

unsafe fn show_uid_list(seq: *mut c_void, separator: *const u8, once: bool) {
    let (keys, count) = keys(once);
    // SAFETY: the export caller supplies a live seq_file and an optional C-string delimiter.
    unsafe {
        for &uid in &keys[..count] {
            bindings::seq_printf(
                seq.cast(),
                c_str!("%d%s").as_char_ptr(),
                uid as i32,
                separator,
            );
        }
    }
}

fn core_uid_hash_add_rust(uid: u32) -> c_int {
    CORE_UIDS.add(uid)
}

fn core_uid_hash_del_rust(uid: u32) -> c_int {
    if CORE_UIDS.remove(uid) {
        0
    } else {
        ENOENT.to_errno()
    }
}

fn core_uid_hash_find_rust(uid: u32) -> c_int {
    CORE_UIDS.find(uid)
}

fn core_uid_hash_clear_rust() {
    CORE_UIDS.clear();
}

unsafe fn core_uid_hash_show_rust(seq: *mut c_void, sep: *const u8) {
    // SAFETY: the C caller lends the seq_file and separator for this synchronous display.
    unsafe { show_uid_list(seq, sep, false) };
}

fn uid_rec_hash_add_rust(uid: u32) -> c_int {
    ONCE_UIDS.add(uid)
}

fn uid_rec_hash_del_rust(uid: u32) -> c_int {
    if ONCE_UIDS.remove(uid) {
        0
    } else {
        ENOENT.to_errno()
    }
}

fn uid_rec_hash_find_rust(uid: u32) -> c_int {
    ONCE_UIDS.find(uid)
}

fn uid_rec_hash_find_and_clear_rust(uid: u32) -> c_int {
    // Every inbound app TCP packet lands here; skip the IRQ-safe lock while
    // the table is empty, which is the common case.
    (uid != 0 && !ONCE_UIDS.is_empty() && ONCE_UIDS.remove(uid)) as c_int
}

fn uid_rec_hash_clear_rust() {
    ONCE_UIDS.clear();
}

unsafe fn uid_rec_hash_show_rust(seq: *mut c_void, sep: *const u8) {
    // SAFETY: the C caller lends the seq_file and separator for this synchronous display.
    unsafe { show_uid_list(seq, sep, true) };
}

lunar::export! {
    fn register_millet_hook(
        kind: c_int,
        recv: Option<RecvHook>,
        send: Option<SendHook>,
        init: Option<InitHook>,
    ) -> c_int => register_millet_hook_rust;
}

lunar::export! {
    fn unregister_millet_hook(kind: c_int) -> c_int => unregister_millet_hook_rust;
}

lunar::export! {
    fn millet_remove_hooks(
        kind: c_int,
        recv: Option<RecvHook>,
        send: Option<SendHook>,
        init: Option<InitHook>,
    ) => millet_remove_hooks_rust;
}

lunar::export! {
    fn init_millet_subsystem(kind: c_int) -> c_int => init_millet_subsystem_rust;
}

lunar::export! {
    unsafe fn millet_sendmsg(kind: u32, task: *mut Task, data: *mut millet_data) -> c_int => millet_sendmsg_rust;
}

lunar::export! {
    unsafe fn millet_sendto_user(
    _task: *mut Task,
    data: *mut millet_data,
    sock: *mut millet_sock,
) -> c_int => millet_sendto_user_rust;
}

lunar::export! {
    fn core_uid_hash_add(uid: u32) -> c_int => core_uid_hash_add_rust;
}

lunar::export! {
    fn core_uid_hash_del(uid: u32) -> c_int => core_uid_hash_del_rust;
}

lunar::export! {
    fn core_uid_hash_find(uid: u32) -> c_int => core_uid_hash_find_rust;
}

lunar::export! {
    fn core_uid_hash_clear() => core_uid_hash_clear_rust;
}

lunar::export! {
    unsafe fn core_uid_hash_show(seq: *mut c_void, sep: *const u8) => core_uid_hash_show_rust;
}

lunar::export! {
    fn uid_rec_hash_add(uid: u32) -> c_int => uid_rec_hash_add_rust;
}

lunar::export! {
    fn uid_rec_hash_del(uid: u32) -> c_int => uid_rec_hash_del_rust;
}

lunar::export! {
    fn uid_rec_hash_find(uid: u32) -> c_int => uid_rec_hash_find_rust;
}

lunar::export! {
    fn uid_rec_hash_find_and_clear(uid: u32) -> c_int => uid_rec_hash_find_and_clear_rust;
}

lunar::export! {
    fn uid_rec_hash_clear() => uid_rec_hash_clear_rust;
}

lunar::export! {
    unsafe fn uid_rec_hash_show(seq: *mut c_void, sep: *const u8) => uid_rec_hash_show_rust;
}

pub(crate) fn open(module: &'static ThisModule) -> Result<lunar::netlink::Registration> {
    // SAFETY: MilletCore owns the registration until its Drop runs, before unloading the
    // endpoint and receive callback. Neither sends nor reception can discard the owner.
    let registration = unsafe { ENDPOINT.open(module, 0) }?;
    SOCK.socket
        .store(ENDPOINT.socket_address(), Ordering::Release);
    Ok(registration)
}

pub(crate) fn cleanup() {
    SOCK.socket.store(ptr::null_mut(), Ordering::Release);
    drain();
    ONCE_UIDS.clear();
    CORE_UIDS.clear();
}

pub(crate) fn slot_stats(kind: usize) -> (Stats, [u8; 32]) {
    let slot = &SOCK.mods[kind];
    let guard = slot.lock.lock();
    // SAFETY: the slot's lock exclusively protects this initialized stats cell.
    let stats = unsafe { *slot.stat.get() };
    drop(guard);
    let _guard = REG_LOCK.lock();
    // SAFETY: the publication lock serializes all accesses to the slot name.
    let name = unsafe { *slot.name.get() };
    (stats, name)
}

pub(crate) fn reset_stats() {
    for slot in &SOCK.mods[1..] {
        let _guard = slot.lock.lock();
        // SAFETY: the slot lock excludes every other access to these stats.
        unsafe { *slot.stat.get() = Stats::default() };
    }
}

pub(crate) fn keys(once: bool) -> ([u32; 128], usize) {
    if once {
        ONCE_UIDS.keys()
    } else {
        CORE_UIDS.keys()
    }
}

pub(crate) fn blacklist(pid: bool) -> &'static [AtomicU32; 10] {
    if pid {
        &core_black_pid_rec
    } else {
        &core_black_uid_rec
    }
}

// SPDX-License-Identifier: GPL-2.0
//! Wire layouts of the native millet ABI and their assertions.
#![expect(
    dead_code,
    reason = "the wire layouts mirror the whole C ABI, of which each object uses a part"
)]

use core::cell::UnsafeCell;
use core::sync::atomic::{
    AtomicI32,
    AtomicPtr, //
};
use lunar::ffi::c_void;

pub(crate) type Task = c_void;
pub(crate) const USER_MAGIC: u64 = 0xabcd_dcba;
pub(crate) const KERNEL_MAGIC: u64 = 0x1234_1234;

pub(crate) const NAMES: [&str; 7] = [
    "NULL",
    "SIG",
    "BINDER",
    "BINDER_STAT",
    "MEM",
    "PKG",
    "HANDSHK",
];

pub(crate) type Oem = oem_binder_hook;

const _: () = assert!(core::mem::size_of::<Data>() == 144);

const _: () = assert!(core::mem::size_of::<Conf>() == 80);

const _: () = assert!(core::mem::size_of::<Mod>() == 120);

const _: () = assert!(core::mem::size_of::<Sock>() == 0x350);

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Data {
    pub(crate) owner: i32,
    pub(crate) monitor: i32,
    pub(crate) msg_type: i32,
    pub(crate) pad0: u32,
    pub(crate) src_port: u64,
    pub(crate) dst_port: u64,
    pub(crate) uid: i32,
    pub(crate) pad1: u32,
    pub(crate) sec: u64,
    pub(crate) nsec: i64,
    pub(crate) pri: [u64; 6],
    pub(crate) private: [u8; 40],
}

impl Data {
    pub(crate) const fn zero() -> Self {
        Self {
            owner: 0,
            monitor: 0,
            msg_type: 0,
            pad0: 0,
            src_port: 0,
            dst_port: 0,
            uid: 0,
            pad1: 0,
            sec: 0,
            nsec: 0,
            pri: [0; 6],
            private: [0; 40],
        }
    }

    pub(crate) fn int(&self, offset: usize) -> i32 {
        i32::from_ne_bytes(self.private[offset..offset + 4].try_into().unwrap())
    }

    pub(crate) fn set_int(&mut self, offset: usize, value: i32) {
        self.private[offset..offset + 4].copy_from_slice(&value.to_ne_bytes());
    }

    pub(crate) fn task(&self, offset: usize) -> *mut Task {
        usize::from_ne_bytes(self.private[offset..offset + 8].try_into().unwrap()) as *mut Task
    }

    pub(crate) fn set_task(&mut self, offset: usize, task: *mut Task) {
        self.private[offset..offset + 8].copy_from_slice(&(task as usize).to_ne_bytes());
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Conf {
    pub(crate) owner: i32,
    pub(crate) msg_type: i32,
    pub(crate) src_port: u64,
    pub(crate) dst_port: u64,
    pub(crate) pri: [u64; 6],
    pub(crate) arg: i32,
    pub(crate) uid: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Stats {
    pub(crate) suc: u64,
    pub(crate) fail: u64,
    pub(crate) runtime: u64,
}

#[repr(C)]
pub(crate) struct Mod {
    pub(crate) id: i32,
    pub(crate) monitor: AtomicI32,
    pub(crate) port: AtomicI32,
    pub(crate) loop_init: AtomicI32,
    pub(crate) recv: AtomicPtr<c_void>,
    pub(crate) send: AtomicPtr<c_void>,
    pub(crate) init: AtomicPtr<c_void>,
    pub(crate) lock: super::IrqLock,
    pub(crate) stat: UnsafeCell<Stats>,
    pub(crate) name: UnsafeCell<[u8; 32]>,
    pub(crate) private: AtomicPtr<c_void>,
    pub(crate) has_init: AtomicI32,
}

// SAFETY: the core stats and name locks serialize their respective cells; other mutable fields are atomic.
unsafe impl Sync for Mod {}

impl Mod {
    pub(crate) const fn new() -> Self {
        Self {
            id: 0,
            monitor: AtomicI32::new(0),
            port: AtomicI32::new(0),
            loop_init: AtomicI32::new(0),
            recv: AtomicPtr::new(core::ptr::null_mut()),
            send: AtomicPtr::new(core::ptr::null_mut()),
            init: AtomicPtr::new(core::ptr::null_mut()),
            lock: super::IrqLock::new(),
            stat: UnsafeCell::new(Stats {
                suc: 0,
                fail: 0,
                runtime: 0,
            }),
            name: UnsafeCell::new([0; 32]),
            private: AtomicPtr::new(core::ptr::null_mut()),
            has_init: AtomicI32::new(0),
        }
    }
}

#[repr(C)]
pub(crate) struct Sock {
    pub(crate) socket: AtomicPtr<c_void>,
    pub(crate) mods: [Mod; 7],
}

impl Sock {
    pub(crate) const fn new() -> Self {
        Self {
            socket: AtomicPtr::new(core::ptr::null_mut()),
            mods: [const { Mod::new() }; 7],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct oem_binder_hook {
    pub(crate) threshold: u64,
    pub(crate) space: u64,
    pub(crate) overflow: *mut c_void,
    pub(crate) reply: *mut c_void,
    pub(crate) transaction: *mut c_void,
    pub(crate) wait: *mut c_void,
    pub(crate) query: *mut c_void,
}

#[repr(C)]
pub(crate) struct millet_data(Data);

#[repr(C)]
pub(crate) struct millet_sock(Sock);

// These are code pointers, never pointers to mutable callback data. Provider
// SRCU protects their executable lifetime; consumers remove them before exit.
// SAFETY: the payload is copied under the publication lock; the pointers are code addresses.
unsafe impl Send for Oem {}

// SAFETY: sharing a snapshot exposes code addresses only; invocation requires the SRCU pin.
unsafe impl Sync for Oem {}

impl Oem {
    pub(crate) const fn zero() -> Self {
        Self {
            threshold: 0,
            space: 0,
            overflow: core::ptr::null_mut(),
            reply: core::ptr::null_mut(),
            transaction: core::ptr::null_mut(),
            wait: core::ptr::null_mut(),
            query: core::ptr::null_mut(),
        }
    }
}

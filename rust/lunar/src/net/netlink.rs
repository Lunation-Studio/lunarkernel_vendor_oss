// SPDX-License-Identifier: GPL-2.0

//! Kernel netlink sockets in the initial network namespace.

use crate::bindings;
use crate::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::{
    self,
    NonNull, //
};
use core::sync::atomic::{
    AtomicBool,
    AtomicPtr,
    Ordering, //
};
use kernel::prelude::*;

const PROTOCOLS: usize = 32;

/// Allocation context for netlink messages.
#[derive(Clone, Copy)]
pub enum Allocation {
    /// May sleep while allocating.
    Sleepable,
    /// Must not sleep while allocating.
    Atomic,
}

struct Slot {
    reserved: AtomicBool,
    endpoint: AtomicPtr<Endpoint>,
}

static SLOTS: [Slot; PROTOCOLS] = [const {
    Slot {
        reserved: AtomicBool::new(false),
        endpoint: AtomicPtr::new(ptr::null_mut()),
    }
}; PROTOCOLS];

struct ReadSide(i32, PhantomData<*mut ()>);

impl ReadSide {
    fn new() -> Result<Self> {
        // SAFETY: the helper checks initialization before acquiring the permanent SRCU domain.
        let index = unsafe { bindings::netlink_read_lock() };
        kernel::error::to_result(index)?;
        Ok(Self(index, PhantomData))
    }
}

impl Drop for ReadSide {
    fn drop(&mut self) {
        // SAFETY: the guard matches one acquisition on this task.
        unsafe { bindings::netlink_read_unlock(self.0) };
    }
}

/// A permanent endpoint description and a publication point for its live socket.
pub struct Endpoint {
    protocol: u8,
    receive: fn(Input<'_>),
    socket: AtomicPtr<c_void>,
}

impl Endpoint {
    /// Describes a single kernel socket, with a callback taking a scoped packet view.
    #[doc(hidden)]
    pub const fn __new(protocol: u8, receive: fn(Input<'_>)) -> Self {
        Self {
            protocol,
            receive,
            socket: AtomicPtr::new(ptr::null_mut()),
        }
    }

    /// Opens the endpoint in process context.
    ///
    /// # Safety
    /// The endpoint, callback code and `module` must stay live until the owner is dropped.
    /// Do not forget the owner or drop it from a netlink input callback.
    pub unsafe fn open(
        &'static self,
        module: &'static ThisModule,
        groups: u16,
    ) -> Result<Registration> {
        let slot = SLOTS.get(usize::from(self.protocol)).ok_or(EINVAL)?;
        if slot.reserved.swap(true, Ordering::AcqRel) {
            return Err(EBUSY);
        }
        let protocol = i32::from(self.protocol);
        // SAFETY: reserved protocol is in range; the kernel copies the configuration and
        // calls only the permanent built-in trampoline, not the module callback directly.
        let sk = unsafe { bindings::netlink_open(module.as_ptr(), protocol, groups.into()) };
        let Some(sk) = NonNull::new(sk) else {
            slot.reserved.store(false, Ordering::Release);
            return Err(ENOMEM);
        };
        self.socket.store(sk.as_ptr(), Ordering::Release);
        slot.endpoint
            .store(ptr::from_ref(self).cast_mut(), Ordering::Release);
        Ok(Registration { endpoint: self })
    }

    /// Returns only the address identity of the current socket, for foreign ABI fields.
    pub fn socket_address(&self) -> *mut c_void {
        self.socket.load(Ordering::Acquire)
    }

    /// Sends a datagram without waiting for receiver queue space, consuming it on every path.
    pub fn unicast(&self, packet: Message, destination: u32) -> Result<usize> {
        self.unicast_matching(packet, destination, self.socket_address())
    }

    /// Sends only if `address` is still the owned socket; the address is never dereferenced.
    pub fn unicast_matching(
        &self,
        packet: Message,
        destination: u32,
        address: *mut c_void,
    ) -> Result<usize> {
        let _read = ReadSide::new()?;
        let sk = self.socket_address();
        if sk.is_null() || sk != address {
            return Err(ENODEV);
        }
        // SAFETY: SRCU retains the published socket through the send.
        unsafe { packet.unicast_from_raw(sk, destination) }
    }

    /// Broadcasts to a multicast group, excluding the specified port, and consumes the packet.
    pub fn multicast(
        &self,
        packet: Message,
        excluded: u32,
        group: u16,
        allocation: Allocation,
    ) -> Result {
        if group == 0 {
            return Err(EINVAL);
        }
        let _read = ReadSide::new()?;
        let sk = self.socket_address();
        if sk.is_null() {
            return Err(ENODEV);
        }
        // SAFETY: SRCU retains the socket; broadcast consumes the skb and honors these GFP flags.
        count(unsafe {
            bindings::netlink_multicast(
                sk,
                packet.into_raw(),
                excluded,
                group.into(),
                matches!(allocation, Allocation::Atomic),
            )
        })
        .map(|_| ())
    }
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __netlink {
    ($({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         protocol: ($protocol:expr), receive: ($receive:path), },)*) => {
        $($($attrs)*
        /// Declared netlink endpoint.
        $vis static $name: $crate::netlink::Endpoint =
            $crate::netlink::Endpoint::__new($protocol, $receive);)*
    };
}

fn count(ret: i32) -> Result<usize> {
    kernel::error::to_result(ret)?;
    Ok(ret as usize)
}

/// Owns an open endpoint. Drop in sleepable context, never from an input callback.
#[must_use]
pub struct Registration {
    endpoint: &'static Endpoint,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let slot = &SLOTS[usize::from(self.endpoint.protocol)];
        slot.endpoint.store(ptr::null_mut(), Ordering::Release);
        let sk = self.endpoint.socket.swap(ptr::null_mut(), Ordering::AcqRel);
        // SAFETY: only this owner can unpublish/release; wait for both sends and callbacks
        // before closing. Late lookups still reach only the permanent trampoline.
        unsafe {
            bindings::netlink_drain();
            bindings::netlink_close(sk);
        }
        slot.reserved.store(false, Ordering::Release);
    }
}

#[no_mangle]
unsafe extern "C" fn lunar_rust_netlink_input(skb: *mut c_void, sk: *mut c_void, protocol: u32) {
    let Some(slot) = SLOTS.get(protocol as usize) else {
        return;
    };
    let Ok(_read) = ReadSide::new() else {
        return;
    };
    // SAFETY: an acquire load pairs with open's publication; SRCU pins the endpoint and
    // its callback through removal. Comparing sk also rejects packets for an old socket.
    let Some(endpoint) = (unsafe { slot.endpoint.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    if endpoint.socket_address() == sk {
        (endpoint.receive)(Input {
            skb,
            _scope: PhantomData,
        });
    }
}

/// A borrowed datagram, including the kernel-supplied sender credentials.
pub struct Input<'a> {
    skb: *mut c_void,
    _scope: PhantomData<&'a ()>,
}

impl Input<'_> {
    /// Length of the whole skb, including any header(s).
    pub fn len(&self) -> u32 {
        // SAFETY: the netlink callback retains the skb for this view.
        unsafe { bindings::skb_len(self.skb) }
    }

    /// Whether the datagram contains no bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The raw UID authenticated by netlink, not any address in the message header.
    pub fn uid(&self) -> u32 {
        // SAFETY: netlink initialized the credentials in this received skb's control buffer.
        unsafe { bindings::netlink_uid(self.skb) }
    }

    /// Copies exact bytes from a possibly nonlinear skb, or reports truncation.
    pub fn copy_into(&self, offset: u32, dst: &mut [u8]) -> Result {
        let end = offset
            .checked_add(u32::try_from(dst.len()).map_err(|_| EINVAL)?)
            .ok_or(EINVAL)?;
        if end > self.len() || end > i32::MAX as u32 {
            return Err(EINVAL);
        }
        // SAFETY: the live skb contains this byte range, and dst is exclusively writable.
        kernel::error::to_result(unsafe {
            bindings::skb_copy_bits(
                self.skb.cast(),
                offset as i32,
                dst.as_mut_ptr().cast(),
                dst.len() as i32,
            )
        })
    }
}

/// A zero-initialized, writable payload in an owned skb with one netlink header.
pub struct Message {
    skb: NonNull<c_void>,
    payload: NonNull<u8>,
    len: usize,
}

impl Message {
    /// Allocates a message; choose flags appropriate for the current calling context.
    pub fn new(
        len: usize,
        port: u32,
        sequence: u32,
        kind: u16,
        header_flags: u16,
        allocation: Allocation,
    ) -> Result<Self> {
        if len > (i32::MAX - 32) as usize {
            return Err(EINVAL);
        }
        let mut payload = ptr::null_mut();
        // SAFETY: the bounded length fits both netlink's signed size and alignment arithmetic.
        // The helper returns a uniquely owned skb with an initialized payload or NULL.
        let skb = unsafe {
            bindings::netlink_alloc(
                len as u32,
                port,
                sequence,
                kind,
                header_flags,
                matches!(allocation, Allocation::Atomic),
                &mut payload,
            )
        };
        let skb = NonNull::new(skb).ok_or(ENOMEM)?;
        // SAFETY: on success netlink_alloc stores the non-null payload pointer.
        let payload = unsafe { NonNull::new_unchecked(payload.cast()) };
        Ok(Self { skb, payload, len })
    }

    /// Returns the initialized payload, excluding the netlink header and alignment bytes.
    pub fn payload_mut(&mut self) -> &mut [u8] {
        // SAFETY: the unsent skb exclusively owns this initialized byte range.
        unsafe { core::slice::from_raw_parts_mut(self.payload.as_ptr(), self.len) }
    }

    /// Sends through a socket owned by a foreign ABI, consuming this message.
    ///
    /// # Safety
    /// `socket` must be an initialized netlink `struct sock` retained for the call.
    pub unsafe fn unicast_from_raw(self, socket: *mut c_void, destination: u32) -> Result<usize> {
        // SAFETY: the caller retains the socket and netlink takes ownership of this skb.
        count(unsafe { bindings::netlink_send(socket, self.into_raw(), destination) })
    }

    fn into_raw(self) -> *mut c_void {
        let raw = self.skb.as_ptr();
        core::mem::forget(self);
        raw
    }
}

impl Drop for Message {
    fn drop(&mut self) {
        // SAFETY: ownership was not transferred; this is the single skb release.
        unsafe { bindings::netlink_free(self.skb.as_ptr()) };
    }
}

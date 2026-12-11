// SPDX-License-Identifier: GPL-2.0

//! Scoped IPv4 and IPv6 local netfilter hooks in the initial network namespace.

use crate::bindings;
use crate::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::NonNull;
use kernel::prelude::*;

#[cfg(all(CONFIG_LUNAR_RUST_LUNAR_NETWORK, CONFIG_NETFILTER))]
#[path = "netfilter_ext.rs"]
mod ext;

#[cfg(all(CONFIG_LUNAR_RUST_LUNAR_NETWORK, CONFIG_NETFILTER))]
pub use ext::{
    Conntrack,
    ConntrackInfo,
    HookSpec,
    HookState,
    InterfaceName, //
};

const TCP_TIME_WAIT: u32 = 6;
const TCP_NEW_SYN_RECV: u32 = 12;

/// IP protocol family of a local hook.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Family {
    /// IPv4.
    Ipv4 = 2,
    /// IPv6.
    Ipv6 = 10,
}

/// IPv4 and IPv6 hook points.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Point {
    /// Before routing an ingress packet.
    PreRouting = 0,
    /// Traffic being delivered locally.
    Input = 1,
    /// Locally generated traffic.
    Output = 3,
    /// After routing an egress packet.
    PostRouting = 4,
}

/// Verdicts that leave skb ownership with netfilter.
#[repr(u32)]
pub enum Verdict {
    /// Drop this packet.
    Drop = 0,
    /// Continue traversal.
    Accept = 1,
}

/// Shared packet observer. Runs without sleeping in the netfilter read-side section.
pub trait Hook: 'static {
    /// The protocol family.
    const FAMILY: Family;
    /// The local hook point.
    const POINT: Point;
    /// Execution order at the hook point, lowest first.
    const PRIORITY: i32;

    /// Handles a packet without taking ownership from netfilter.
    fn receive(packet: Packet<'_>) -> Verdict;
}

/// Owns a single registration; dropping unregisters and waits for in-flight hooks.
#[must_use]
pub struct Registration(NonNull<c_void>);

// SAFETY: the owned registration has a permanent address and synchronized kernel teardown.
unsafe impl Send for Registration {}

// SAFETY: sharing this handle exposes no operations on the underlying registration.
unsafe impl Sync for Registration {}

impl Registration {
    /// Registers in process context.
    ///
    /// # Safety
    /// The hook code and anything it addresses must remain live until the owner is dropped.
    /// Do not forget the owner or drop it from inside a netfilter hook.
    pub unsafe fn new<T: Hook>() -> Result<Self> {
        // SAFETY: the kernel owns a stable copy of the operations until our matching drop.
        // The thunk has the declared C type and accesses only callback-scoped packet data.
        let raw = unsafe {
            bindings::packet_hook_register(
                T::FAMILY as u8,
                T::POINT as u32,
                T::PRIORITY,
                Some(receive::<T>),
            )
        };
        let raw = kernel::error::from_err_ptr(raw)?;
        Ok(Self(NonNull::new(raw).ok_or(ENOMEM)?))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        #[cfg(all(CONFIG_LUNAR_RUST_LUNAR_NETWORK, CONFIG_NETFILTER))]
        // SAFETY: The owner carries either the native aligned handle or the tagged batch owner.
        if unsafe { ext::drop_batch(self.0) } {
            return;
        }
        // SAFETY: this handle exclusively owns the registration and drops in process context.
        unsafe { bindings::packet_hook_unregister(self.0.as_ptr()) };
    }
}

unsafe extern "C" fn receive<T: Hook>(skb: *mut c_void) -> u32 {
    T::receive(Packet {
        skb,
        family: T::FAMILY,
        _scope: PhantomData,
    }) as u32
}

/// A shared view of the skb, scoped to the netfilter hook invocation.
pub struct Packet<'a> {
    skb: *mut c_void,
    family: Family,
    _scope: PhantomData<&'a ()>,
}

impl Packet<'_> {
    /// The packet's registered hook family.
    pub fn family(&self) -> Family {
        self.family
    }

    /// IP transport protocol, following IPv6 extension headers and rejecting truncation.
    pub fn transport_protocol(&self) -> Option<u8> {
        // SAFETY: the hook owns a live skb and the family matches the registered header type.
        u8::try_from(unsafe { bindings::packet_ip_protocol(self.skb, self.family as u8) }).ok()
    }

    /// The attached socket, protected by skb ownership or the kernel's network RCU section.
    pub fn socket(&self) -> Option<Socket<'_>> {
        // SAFETY: the live skb's attached socket is protected by its destructor/RCU protocol.
        let raw = unsafe { bindings::packet_socket(self.skb) };
        Some(Socket {
            raw: NonNull::new(raw)?,
            _scope: PhantomData,
        })
    }
}

/// A callback-scoped socket, possibly a request or TIME_WAIT socket.
pub struct Socket<'a> {
    raw: NonNull<c_void>,
    _scope: PhantomData<(&'a (), *mut ())>,
}

impl Socket<'_> {
    /// TCP state from the common header, also present on request and TIME_WAIT sockets.
    pub fn state(&self) -> u32 {
        // SAFETY: all socket variants have a live sock_common header during this borrow.
        unsafe { bindings::packet_socket_state(self.raw.as_ptr()) }
    }

    /// Whether this is a connection request, as opposed to a full or TIME_WAIT socket.
    pub fn is_request(&self) -> bool {
        self.state() == TCP_NEW_SYN_RECV
    }

    /// Returns the retained listener for a TCP_NEW_SYN_RECV request, if there is one.
    /// BPF-prefetched syncookie requests do not take a listener reference.
    pub fn request_listener(&self) -> Option<Socket<'_>> {
        // SAFETY: this mode returns only a listener pinned by the request.
        unsafe { self.listener(false) }
    }

    /// Returns a TCP_NEW_SYN_RECV request's listener, even if the request only borrows it.
    ///
    /// # Safety
    /// Any borrowed listener must remain live for the lifetime of the returned view.
    /// A new RCU read section does not prove this after asynchronous reinjection.
    pub unsafe fn request_listener_unchecked(&self) -> Option<Socket<'_>> {
        // SAFETY: the caller establishes the borrowed listener's lifetime.
        unsafe { self.listener(true) }
    }

    unsafe fn listener(&self, borrowed: bool) -> Option<Socket<'_>> {
        if !self.is_request() {
            return None;
        }
        // SAFETY: NEW_SYN_RECV identifies a live request. The mode either requires a
        // pinned listener or delegates the lifetime of a borrowed listener to the caller.
        let raw = unsafe { bindings::packet_socket_listener(self.raw.as_ptr(), borrowed) };
        Some(Socket {
            raw: NonNull::new(raw)?,
            _scope: PhantomData,
        })
    }

    /// Raw inode UID, if this full socket is still attached to a userspace socket.
    pub fn inode_uid(&self) -> Option<u32> {
        if matches!(self.state(), TCP_TIME_WAIT | TCP_NEW_SYN_RECV) {
            return None;
        }
        let mut uid = 0;
        // SAFETY: a full socket cannot turn into a TIME_WAIT or request allocation. The helper
        // holds sk_callback_lock across dereferencing sk_socket and reading the inode UID.
        unsafe { bindings::packet_socket_uid(self.raw.as_ptr(), &mut uid) }.then_some(uid)
    }
}

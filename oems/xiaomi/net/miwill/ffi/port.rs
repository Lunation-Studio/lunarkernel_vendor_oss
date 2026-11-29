// SPDX-License-Identifier: GPL-2.0-only

//! Lower ports, published to RCU readers in attach order.

use core::{
    marker::PhantomData,
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        AtomicPtr,
        Ordering, //
    }, //
};
use lunar::{
    bindings::net_device,
    netdev::{
        Device,
        Rtnl, //
    },
    prelude::*,
    sync::rcu, //
};

use super::device::Priv;

/// One lower Ethernet device of a link. It is also the data of its RX handler.
pub(super) struct Port {
    lower: NonNull<net_device>,
    upper: NonNull<net_device>,
    linkup: AtomicBool,
    orig_mtu: u32,
    next: AtomicPtr<Port>,
}

impl Port {
    /// Allocates an unpublished port for `lower`, which RTNL keeps live until attach takes a
    /// reference.
    pub(super) fn new(
        upper: Device<'_>,
        lower: Device<'_>,
        orig_mtu: u32,
    ) -> Result<NonNull<Self>> {
        let port = KBox::new(
            Self {
                lower: NonNull::new(lower.as_ptr()).ok_or(EINVAL)?,
                upper: NonNull::new(upper.as_ptr()).ok_or(EINVAL)?,
                linkup: AtomicBool::new(false),
                orig_mtu,
                next: AtomicPtr::new(ptr::null_mut()),
            },
            GFP_KERNEL,
        )?;
        Ok(NonNull::from(KBox::leak(port)))
    }

    /// Frees a port that is unpublished and has no RX handler registered.
    ///
    /// # Safety
    /// `port` comes from [`Port::new`], and no reader can reach it any more.
    pub(super) unsafe fn free(port: NonNull<Self>) {
        // SAFETY: The caller passes back the unique owner allocated by new.
        drop(unsafe { KBox::from_raw(port.as_ptr()) });
    }

    /// The lower device. The port holds a reference to it while published.
    pub(super) fn lower(&self) -> Device<'_> {
        // SAFETY: RTNL keeps the lower device live until attach takes a reference, and the
        // reference is put only after the port is unpublished and its readers are drained.
        unsafe { Device::from_raw(self.lower.as_ptr()) }
    }

    /// The MiWiLL link that owns this port.
    pub(super) fn link(&self) -> &Priv {
        // SAFETY: The upper device is an initialized MiWiLL device, and ndo_uninit detaches
        // every port, draining its readers, before the device can be freed.
        unsafe { Priv::of(self.upper.as_ptr()) }
    }

    pub(super) fn orig_mtu(&self) -> u32 {
        self.orig_mtu
    }

    /// The port published after this one.
    pub(super) fn next(&self) -> *mut Port {
        self.next.load(Ordering::Acquire)
    }

    /// Whether the data path may send on this port.
    pub(super) fn txable(&self) -> bool {
        self.linkup.load(Ordering::Relaxed)
    }

    pub(super) fn set_linkup(&self, up: bool) {
        self.linkup.store(up, Ordering::Relaxed);
    }
}

/// The ports of one link, in attach order. RTNL serializes changes.
pub(super) struct PortList {
    head: AtomicPtr<Port>,
}

impl PortList {
    pub(super) const fn new() -> Self {
        Self {
            head: AtomicPtr::new(ptr::null_mut()),
        }
    }

    /// Iterates the published ports in an RCU read-side section.
    pub(super) fn iter<'a>(&'a self, _rcu: &'a rcu::Guard) -> Iter<'a> {
        Iter {
            next: self.head.load(Ordering::Acquire),
            _list: PhantomData,
        }
    }

    /// Iterates the published ports under RTNL. The caller detaches no port meanwhile.
    pub(super) fn iter_rtnl<'a>(&'a self, _rtnl: &'a Rtnl) -> Iter<'a> {
        Iter {
            next: self.head.load(Ordering::Acquire),
            _list: PhantomData,
        }
    }

    /// The first published port, for a walk whose caller proves the ports live itself.
    pub(super) fn head(&self) -> *mut Port {
        self.head.load(Ordering::Acquire)
    }

    /// The first port, for detaching all ports one by one.
    pub(super) fn first(&self, _rtnl: &Rtnl) -> Option<NonNull<Port>> {
        NonNull::new(self.head.load(Ordering::Acquire))
    }

    /// Whether any port can transmit.
    pub(super) fn any_txable(&self, rtnl: &Rtnl) -> bool {
        self.iter_rtnl(rtnl).any(Port::txable)
    }

    fn slot<'a>(&'a self, rtnl: &'a Rtnl, target: *mut Port) -> Option<&'a AtomicPtr<Port>> {
        if self.head.load(Ordering::Acquire) == target {
            return Some(&self.head);
        }
        self.iter_rtnl(rtnl)
            .map(|port| &port.next)
            .find(|next| next.load(Ordering::Acquire) == target)
    }

    /// Publishes a new port at the end of the list. The list keeps the owning pointer from
    /// [`Port::new`], so the port can later be freed through it.
    pub(super) fn push(&self, rtnl: &Rtnl, port: NonNull<Port>) {
        let tail = self.slot(rtnl, ptr::null_mut());
        debug_assert!(tail.is_some(), "the list has no tail");
        if let Some(tail) = tail {
            tail.store(port.as_ptr(), Ordering::Release);
        }
    }

    /// Unpublishes a port. Readers that already hold it still see the ports after it.
    pub(super) fn remove(&self, rtnl: &Rtnl, port: &Port) {
        let target = ptr::from_ref(port).cast_mut();
        let slot = self.slot(rtnl, target);
        debug_assert!(slot.is_some(), "the port is not published");
        if let Some(slot) = slot {
            slot.store(port.next.load(Ordering::Acquire), Ordering::Release);
        }
    }
}

/// An iterator over published ports. The borrow keeps RCU or RTNL held.
pub(super) struct Iter<'a> {
    next: *mut Port,
    _list: PhantomData<&'a Port>,
}

impl<'a> Iterator for Iter<'a> {
    type Item = &'a Port;

    fn next(&mut self) -> Option<&'a Port> {
        // SAFETY: A published port is freed only after it is unpublished and a network grace
        // period has passed, both under RTNL. The borrow holds RCU, or RTNL with no detach.
        let port = unsafe { self.next.as_ref()? };
        self.next = port.next.load(Ordering::Acquire);
        Some(port)
    }
}

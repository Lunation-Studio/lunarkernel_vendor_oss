// SPDX-License-Identifier: GPL-2.0-only

//! MiWiLL netdevice registration, the kernel interfaces of the link, and its lower ports,
//! published to RCU readers in attach order.

#![allow(unsafe_code)]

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
    bindings::{
        self,
        net_device, //
    },
    netdev::{
        Device as NetDevice,
        LinkRegistration,
        Rtnl, //
    },
    notifier::netdev::Registration,
    prelude::*,
    sync::rcu, //
};

pub(crate) use link::Device;

use link::Priv;

mod control;
mod link;
mod protocol;
pub(crate) mod tracker;

lunar::module_version! {
    miwill {
        version: c"1.0",
    },
}

pub(crate) struct Driver {
    _flow: tracker::Owner,
    _links: LinkRegistration<link::Priv>,
    _notifier: Registration<link::Events>,
    _control: control::Owner,
}

impl Driver {
    pub(crate) fn start() -> Result<Self> {
        crate::mode::init()?;
        tracker::init()?;
        control::init()?;
        let control = control::Owner::start()?;
        // SAFETY: The driver drops the observer after deleting its links and before module exit.
        let notifier = unsafe { Registration::new(link::Events) }?;
        let links = link::register()?;
        for _ in 0..MIWILL_COUNT.get() {
            links.create(c"miw_oem%d", 16, 16)?;
            // SAFETY: Module initialization is sleepable and holds no device locks here.
            unsafe { bindings::netdev_resched() };
        }
        let flow = tracker::Owner::start()?;
        control::enable(true);
        Ok(Self {
            _flow: flow,
            _links: links,
            _notifier: notifier,
            _control: control,
        })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        control::enable(false);
    }
}

/// One lower Ethernet device of a link. It is also the data of its RX handler.
struct Port {
    lower: NonNull<net_device>,
    upper: NonNull<net_device>,
    linkup: AtomicBool,
    orig_mtu: u32,
    next: AtomicPtr<Port>,
}

impl Port {
    /// Allocates an unpublished port for `lower`, which RTNL keeps live until attach takes a
    /// reference.
    fn new(upper: NetDevice<'_>, lower: NetDevice<'_>, orig_mtu: u32) -> Result<NonNull<Self>> {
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
    unsafe fn free(port: NonNull<Self>) {
        // SAFETY: The caller passes back the unique owner allocated by new.
        drop(unsafe { KBox::from_raw(port.as_ptr()) });
    }

    /// The lower device. The port holds a reference to it while published.
    fn lower(&self) -> NetDevice<'_> {
        // SAFETY: RTNL keeps the lower device live until attach takes a reference, and the
        // reference is put only after the port is unpublished and its readers are drained.
        unsafe { NetDevice::from_raw(self.lower.as_ptr()) }
    }

    /// The MiWiLL link that owns this port.
    fn link(&self) -> &Priv {
        // SAFETY: The upper device is an initialized MiWiLL device, and ndo_uninit detaches
        // every port, draining its readers, before the device can be freed.
        unsafe { Priv::of(self.upper.as_ptr()) }
    }

    fn orig_mtu(&self) -> u32 {
        self.orig_mtu
    }

    /// The port published after this one.
    fn next(&self) -> *mut Port {
        self.next.load(Ordering::Acquire)
    }

    /// Whether the data path may send on this port.
    fn txable(&self) -> bool {
        self.linkup.load(Ordering::Relaxed)
    }

    fn set_linkup(&self, up: bool) {
        self.linkup.store(up, Ordering::Relaxed);
    }
}

/// The ports of one link, in attach order. RTNL serializes changes.
struct PortList {
    head: AtomicPtr<Port>,
}

impl PortList {
    const fn new() -> Self {
        Self {
            head: AtomicPtr::new(ptr::null_mut()),
        }
    }

    /// Iterates the published ports in an RCU read-side section.
    fn iter<'a>(&'a self, _rcu: &'a rcu::Guard) -> Iter<'a> {
        Iter {
            next: self.head.load(Ordering::Acquire),
            _list: PhantomData,
        }
    }

    /// Iterates the published ports under RTNL. The caller detaches no port meanwhile.
    fn iter_rtnl<'a>(&'a self, _rtnl: &'a Rtnl) -> Iter<'a> {
        Iter {
            next: self.head.load(Ordering::Acquire),
            _list: PhantomData,
        }
    }

    /// The first published port, for a walk whose caller proves the ports live itself.
    fn head(&self) -> *mut Port {
        self.head.load(Ordering::Acquire)
    }

    /// The first port, for detaching all ports one by one.
    fn first(&self, _rtnl: &Rtnl) -> Option<NonNull<Port>> {
        NonNull::new(self.head.load(Ordering::Acquire))
    }

    /// Whether any port can transmit.
    fn any_txable(&self, rtnl: &Rtnl) -> bool {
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
    fn push(&self, rtnl: &Rtnl, port: NonNull<Port>) {
        let tail = self.slot(rtnl, ptr::null_mut());
        debug_assert!(tail.is_some(), "the list has no tail");
        if let Some(tail) = tail {
            tail.store(port.as_ptr(), Ordering::Release);
        }
    }

    /// Unpublishes a port. Readers that already hold it still see the ports after it.
    fn remove(&self, rtnl: &Rtnl, port: &Port) {
        let target = ptr::from_ref(port).cast_mut();
        let slot = self.slot(rtnl, target);
        debug_assert!(slot.is_some(), "the port is not published");
        if let Some(slot) = slot {
            slot.store(port.next.load(Ordering::Acquire), Ordering::Release);
        }
    }
}

/// An iterator over published ports. The borrow keeps RCU or RTNL held.
struct Iter<'a> {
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

lunar::params! {
    MIWILL_COUNT: i32 {
        name: miwill_cnt,
        default: 1,
        perm: root_read,
        description: "Number of miwill devices",
    },
}

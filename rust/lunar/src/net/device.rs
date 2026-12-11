// SPDX-License-Identifier: GPL-2.0

//! Address-stable rtnetlink and netdevice operations.

use crate::{
    bindings,
    skb::OwnedSkb, //
};
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    mem::{
        align_of,
        size_of, //
    },
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicBool,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*,
    types::Opaque, //
};

pub use bindings::{
    lunar_device_callbacks as DeviceOps,
    lunar_ether_config as EtherConfig,
    lunar_ethtool_callbacks as EthtoolOps,
    lunar_link_callbacks as LinkCallbacks,
    lunar_netdev_state as DeviceState, //
};

#[path = "rx_handler.rs"]
pub mod rx_handler;

/// Proof that the caller holds the global RTNL mutex on the current task.
pub struct Rtnl(PhantomData<*mut ()>);

impl Rtnl {
    /// Acquires RTNL. Call from sleepable context with RTNL unheld.
    pub fn lock() -> RtnlGuard {
        // SAFETY: The guard releases the kernel mutex on this same task.
        unsafe { bindings::rtnl_lock() };
        RtnlGuard(Rtnl(PhantomData))
    }

    /// Runs a callback that is already under RTNL.
    ///
    /// # Safety
    /// The current task must hold RTNL throughout `call`.
    pub unsafe fn in_callback<R>(call: impl FnOnce(&Self) -> R) -> R {
        // SAFETY: The caller holds RTNL. The C assertion provides a lockdep diagnostic.
        unsafe { bindings::netdev_assert_rtnl() };
        call(&Self(PhantomData))
    }

    /// Borrows a named device in the initial network namespace under RTNL.
    pub fn lookup(&self, name: &CStr) -> Option<Device<'_>> {
        let net = &raw mut bindings::init_net;
        // SAFETY: RTNL protects the lookup and keeps a returned device live for this borrow.
        let dev = unsafe { bindings::__dev_get_by_name(net, name.as_ptr().cast()) };
        NonNull::new(dev).map(|dev| Device(dev, PhantomData))
    }
}

/// Task-local owner of an RTNL acquisition.
pub struct RtnlGuard(Rtnl);

impl core::ops::Deref for RtnlGuard {
    type Target = Rtnl;

    fn deref(&self) -> &Rtnl {
        &self.0
    }
}

impl Drop for RtnlGuard {
    fn drop(&mut self) {
        // SAFETY: This non-Send guard owns the RTNL acquisition on this task.
        unsafe { bindings::rtnl_unlock() };
    }
}

/// A borrowed network device. This is a handle to shared C storage, not a Rust reference to it.
#[derive(Clone, Copy)]
pub struct Device<'a>(NonNull<bindings::net_device>, PhantomData<&'a ()>);

impl<'a> Device<'a> {
    /// Borrows a C device.
    ///
    /// # Safety
    /// `dev` must be live and initialized for `'a`, with the relevant kernel lock or reference
    /// held. For setup callbacks the pointer may instead designate the exclusively owned device.
    pub unsafe fn from_raw(dev: *mut bindings::net_device) -> Self {
        // SAFETY: The caller provides a live, non-null pointer.
        Self(unsafe { NonNull::new_unchecked(dev) }, PhantomData)
    }

    /// Returns the original C device pointer.
    pub fn as_ptr(self) -> *mut bindings::net_device {
        self.0.as_ptr()
    }

    /// Gets the address of a typed private region without creating a Rust reference to it.
    ///
    /// # Safety
    /// The allocation must reserve at least `size_of::<T>()` correctly aligned private bytes.
    pub unsafe fn private<T>(self) -> NonNull<T> {
        // SAFETY: netdev_priv returns the aligned region reserved by this device's allocator.
        unsafe { NonNull::new_unchecked(bindings::netdev_private(self.as_ptr()).cast::<T>()) }
    }

    /// Initializes Ethernet defaults and driver-provided overrides.
    ///
    /// # Safety
    /// Only call in setup, with exclusive access to a new device.
    pub unsafe fn setup_ether(self, config: &EtherConfig) {
        // SAFETY: The caller supplies exclusive setup access and an initialized config.
        unsafe { bindings::netdev_ether_setup(self.as_ptr(), config) };
    }

    /// Reads device flags, feature bits, MTU and queue count.
    pub fn state(self) -> DeviceState {
        let mut state = core::mem::MaybeUninit::uninit();
        // SAFETY: The device is live and the helper writes the complete output.
        unsafe {
            bindings::netdev_state(self.as_ptr(), state.as_mut_ptr());
            state.assume_init()
        }
    }

    /// Copies an Ethernet MAC address if the device currently has one.
    pub fn ethernet_address(self) -> Option<[u8; 6]> {
        let mut address = [0; 6];
        // SAFETY: The device is live and output has room for six bytes.
        unsafe { bindings::netdev_copy_addr(self.as_ptr(), address.as_mut_ptr(), 6) }
            .then_some(address)
    }

    /// Reports whether the netdevice is operational.
    pub fn oper_up(self) -> bool {
        // SAFETY: The device is live, and the kernel provides an operational-state snapshot.
        unsafe { bindings::netdev_oper_up(self.as_ptr()) }
    }

    /// Updates carrier state on this device.
    pub fn set_carrier(self, carrier: bool) {
        // SAFETY: The device remains live for both carrier operations.
        unsafe {
            if carrier {
                bindings::netif_carrier_on(self.as_ptr());
            } else {
                bindings::netif_carrier_off(self.as_ptr());
            }
        }
    }

    /// Starts or stops all TX queues. The driver serializes queue shutdown as needed.
    pub fn set_tx_queues(self, running: bool) {
        // SAFETY: The borrowed device retains its allocated transmit queues.
        unsafe { bindings::netdev_tx_queues(self.as_ptr(), running) };
    }

    /// Selects a TX queue from the recorded RX queue, preserving the qdisc mapping.
    ///
    /// # Safety
    /// The skb must be accessible for exclusive metadata updates in `ndo_select_queue`.
    pub unsafe fn select_rx_queue(self, skb: *mut bindings::sk_buff) -> u16 {
        // SAFETY: The caller gives the qdisc and skb metadata update permission.
        unsafe { bindings::netdev_select_rx_queue(self.as_ptr(), skb) }
    }

    /// Updates driver-owned private flag bits under RTNL.
    ///
    /// # Safety
    /// The caller must own the bits it changes and preserve the kernel's flag invariants.
    pub unsafe fn update_priv_flags(self, _rtnl: &Rtnl, set: u64, clear: u64) {
        // SAFETY: RTNL serializes changes and the caller owns these bits.
        unsafe { bindings::netdev_priv_flags(self.as_ptr(), set, clear) };
    }

    /// Stores the final MTU during `ndo_change_mtu`, after validating and updating any lowers.
    ///
    /// # Safety
    /// Only call from the driver's change-MTU callback with a validated MTU.
    pub unsafe fn store_mtu(self, _rtnl: &Rtnl, mtu: u32) {
        // SAFETY: The callback has successfully applied this MTU and holds RTNL.
        unsafe { bindings::netdev_store_mtu(self.as_ptr(), mtu) };
    }

    /// Announces a change to the lower port's link and transmit state under RTNL.
    pub fn lower_state_changed(self, _rtnl: &Rtnl, up: bool, enabled: bool) {
        // SAFETY: RTNL protects the registered device and its lower-state notifiers.
        unsafe { bindings::netdev_lower_state(self.as_ptr(), up, enabled) };
    }

    /// Sends a new packet through the device. The network stack consumes it for every result.
    pub fn transmit(self, skb: OwnedSkb) -> i32 {
        // SAFETY: The device is live through handoff and the skb is consumed even on error.
        unsafe {
            let skb = skb.into_raw();
            bindings::skb_set_dev(skb, self.as_ptr());
            bindings::__dev_queue_xmit(skb, ptr::null_mut())
        }
    }
}

/// Static storage for one kind's link, device and ethtool tables.
///
/// `Private` is the driver's fixed, C-compatible private layout. All bytes start zeroed.
pub struct LinkOps<Private> {
    link: Opaque<bindings::rtnl_link_ops>,
    device: Opaque<bindings::net_device_ops>,
    ethtool: Opaque<bindings::ethtool_ops>,
    registered: AtomicBool,
    private: PhantomData<fn() -> Private>,
}

// SAFETY: Only the registration owner mutates storage. The kernel synchronizes published users.
unsafe impl<Private> Sync for LinkOps<Private> {}

impl<Private: 'static> LinkOps<Private> {
    /// Creates unregistered storage to be placed in a driver static.
    pub const fn new() -> Self {
        assert!(
            align_of::<Private>() <= bindings::lunar_device_constants_LUNAR_NETDEV_ALIGN as usize
        );
        Self {
            link: Opaque::uninit(),
            device: Opaque::uninit(),
            ethtool: Opaque::uninit(),
            registered: AtomicBool::new(false),
            private: PhantomData,
        }
    }

    /// Installs the callback tables on a freshly allocated device.
    ///
    /// # Safety
    /// This must be the kind's setup callback, with exclusive access to a new device allocated
    /// for `Private`. The registration must retain the tables until all devices are destroyed.
    pub unsafe fn install(&'static self, dev: Device<'_>) {
        // SAFETY: Setup is exclusive and the registration owns these tables through teardown.
        unsafe {
            bindings::netdev_set_ops(
                dev.as_ptr(),
                self.link.get(),
                self.device.get(),
                self.ethtool.get(),
            )
        };
    }

    /// Checks identity by table address before returning the typed private address.
    pub fn private(&self, dev: Device<'_>) -> Option<NonNull<Private>> {
        // SAFETY: The live device's link type determines the private size and alignment.
        unsafe { (bindings::netdev_kind(dev.as_ptr()) == self.link.get()).then(|| dev.private()) }
    }

    /// Registers this kind in rtnetlink, using kernel defaults for absent newlink and dellink.
    ///
    /// # Safety
    /// The callbacks must obey the kernel contracts, including initializing and draining private
    /// state. `setup` must install these tables. The owner must drop the registration before
    /// releasing any callbacks or unloading this module. Call without RTNL held.
    pub unsafe fn register(
        &'static self,
        kind: &'static CStr,
        link: &LinkCallbacks,
        device: &DeviceOps,
        ethtool: &EthtoolOps,
    ) -> Result<LinkRegistration<Private>> {
        if link.setup.is_none() {
            return Err(EINVAL);
        }
        if self.registered.swap(true, Ordering::AcqRel) {
            return Err(EBUSY);
        }
        // SAFETY: This acquisition exclusively initializes the tables before publishing them.
        let result = unsafe {
            bindings::link_ops_init(
                self.link.get(),
                kind.as_ptr().cast(),
                size_of::<Private>(),
                link,
            );
            bindings::net_ops_init(self.device.get().cast(), device);
            bindings::ethtool_ops_init(self.ethtool.get().cast(), ethtool);
            to_result(bindings::rtnl_link_register(self.link.get()))
        };
        if let Err(error) = result {
            self.registered.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(LinkRegistration {
            ops: self,
            setup: link.setup,
        })
    }
}

impl<Private: 'static> Default for LinkOps<Private> {
    fn default() -> Self {
        Self::new()
    }
}

/// Owns registration and all devices that point at its tables.
pub struct LinkRegistration<Private: 'static> {
    ops: &'static LinkOps<Private>,
    setup: Option<unsafe extern "C" fn(*mut bindings::net_device)>,
}

impl<Private> LinkRegistration<Private> {
    /// Allocates and registers a default link with the specified queue counts in init_net.
    pub fn create(&self, name: &CStr, tx: u32, rx: u32) -> Result {
        if tx == 0 || rx == 0 || name.to_bytes().len() >= 16 {
            return Err(EINVAL);
        }
        // SAFETY: The registration owns setup and exactly this private layout.
        let dev = unsafe {
            bindings::alloc_netdev_mqs(
                size_of::<Private>() as i32,
                name.as_ptr().cast(),
                bindings::lunar_device_constants_LUNAR_NET_NAME_ENUM as u8,
                self.setup,
                tx,
                rx,
            )
        };
        if dev.is_null() {
            return Err(ENOMEM);
        }
        let guard = Rtnl::lock();
        // SAFETY: RTNL protects registration. The allocated device is initialized by setup.
        let result = to_result(unsafe { bindings::register_netdevice(dev) });
        drop(guard);
        if result.is_err() {
            // SAFETY: The failed registration left ownership with the caller.
            unsafe { bindings::free_netdev(dev) };
        }
        result
    }
}

impl<Private> Drop for LinkRegistration<Private> {
    fn drop(&mut self) {
        // SAFETY: This owner is unique. Unregister drains SRCU and deletes remaining links.
        unsafe { bindings::rtnl_link_unregister(self.ops.link.get()) };
        self.ops.registered.store(false, Ordering::Release);
    }
}

/// C ABI form of `NETDEV_TX_OK`, with the native enum identity for kCFI.
#[repr(transparent)]
#[cfi_encoding = "9netdev_tx"]
pub struct TxStatus(i32);

impl TxStatus {
    /// Indicates that `ndo_start_xmit` took ownership of the packet.
    pub const OK: Self = Self(0);

    /// Provides the bindgen callback type while retaining the C enum's kCFI identity.
    pub const fn callback(
        func: unsafe extern "C" fn(*mut bindings::sk_buff, *mut bindings::net_device) -> Self,
    ) -> Option<unsafe extern "C" fn(*mut bindings::sk_buff, *mut bindings::net_device) -> i32>
    {
        // SAFETY: TxStatus is ABI-transparent over the integer bindgen uses for the C enum.
        Some(unsafe { core::mem::transmute(func) })
    }
}

/// Writes a terminated driver name and version into an ethtool reply.
pub fn driver_info(info: &mut bindings::ethtool_drvinfo, name: &CStr, version: &CStr) {
    for (field, value) in [(&mut info.driver, name), (&mut info.version, version)] {
        let len = value.to_bytes().len().min(field.len() - 1);
        for (slot, byte) in field[..len].iter_mut().zip(value.to_bytes()) {
            *slot = *byte as _;
        }
        field[len] = 0;
    }
}

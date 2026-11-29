// SPDX-License-Identifier: GPL-2.0-only

//! Netdevice callbacks and the RTNL-protected lower port lifecycle.

use core::{
    mem::size_of,
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicPtr,
        Ordering, //
    }, //
};
use lunar::{
    bindings::{
        self,
        netdev_cmd_NETDEV_CHANGE as NETDEV_CHANGE,
        netdev_cmd_NETDEV_DOWN as NETDEV_DOWN,
        netdev_cmd_NETDEV_UNREGISTER as NETDEV_UNREGISTER,
        netdev_cmd_NETDEV_UP as NETDEV_UP,
        *, //
    },
    error::{
        code::{
            EBUSY,
            EINVAL,
            ENXIO, //
        },
        to_result, //
    },
    ffi::c_ulong,
    netdev::{
        self,
        rx_handler,
        Device as NetDevice,
        DeviceOps,
        EtherConfig,
        EthtoolOps,
        LinkCallbacks,
        LinkOps,
        LinkRegistration,
        Rtnl,
        TxStatus, //
    },
    notifier::netdev::Observer,
    prelude::*,
    raw::Opaque,
    sync::rcu,
    time::{
        Timer,
        TimerKey, //
    }, //
};

use super::{
    datapath::{
        self,
        Receive, //
    },
    port::{
        Port,
        PortList, //
    }, //
};
use crate::state::Link;

const UP: u32 = net_device_flags_IFF_UP;
const ALLMULTI: u32 = net_device_flags_IFF_ALLMULTI;
const PROMISC: u32 = net_device_flags_IFF_PROMISC;
const TEAM_PORT: u64 = netdev_priv_flags_IFF_TEAM_PORT as u64;
const LRO: u64 = lunar_device_constants_LUNAR_FEATURE_LRO as u64;

static LINKS: LinkOps<Priv> = LinkOps::new();
static TIMER_KEY: TimerKey = TimerKey::new();

/// The netdev private area of a MiWiLL link, written in ndo_init.
#[repr(C)]
pub(super) struct Priv {
    pub(super) timer: Opaque<timer_list>,
    dev: AtomicPtr<net_device>,
    pub(super) link: Link,
    pub(super) ports: PortList,
}

// Nothing ever drops the private area: ndo_uninit only detaches the ports.
const _: () = assert!(!core::mem::needs_drop::<Priv>());

impl Priv {
    /// Borrows the private area of an initialized MiWiLL device.
    ///
    /// # Safety
    /// `dev` is a MiWiLL device between the end of ndo_init and its free, and stays so for `'a`.
    pub(super) unsafe fn of<'a>(dev: *mut net_device) -> &'a Self {
        // SAFETY: The caller guarantees the kind, so the area holds an initialized Priv.
        unsafe { NetDevice::from_raw(dev).private::<Self>().as_ref() }
    }

    /// The MiWiLL device itself.
    pub(super) fn device(&self) -> NetDevice<'_> {
        // SAFETY: ndo_init stored the device that owns this private area.
        unsafe { NetDevice::from_raw(self.dev.load(Ordering::Relaxed)) }
    }

    fn timer(&self) -> &Timer<Self> {
        // SAFETY: ndo_init initialized the timer, and it lives as long as the private area.
        unsafe { Timer::of(NonNull::from(self)) }
    }
}

pub(super) fn register() -> Result<LinkRegistration<Priv>> {
    let link = LinkCallbacks {
        setup: Some(setup),
        validate: Some(validate),
        newlink: None,
        dellink: None,
    };
    let device = DeviceOps {
        init: Some(init_link),
        uninit: Some(uninit_link),
        open: Some(open_link),
        stop: Some(stop_link),
        start_xmit: TxStatus::callback(datapath::transmit),
        select_queue: Some(select_queue),
        change_rx_flags: Some(change_rx_flags),
        set_rx_mode: Some(set_rx_mode),
        set_mac_address: Some(bindings::eth_mac_addr),
        change_mtu: Some(change_mtu),
        get_stats64: Some(datapath::stats64),
        fix_features: Some(fix_features),
        change_carrier: Some(change_carrier),
        features_check: Some(features_check),
    };
    let ethtool = EthtoolOps {
        get_drvinfo: Some(drvinfo),
        get_link: Some(bindings::ethtool_op_get_link),
        get_ts_info: Some(bindings::ethtool_op_get_ts_info),
    };
    // SAFETY: All functions obey the relevant kernel context and data lifetimes. The driver
    // retains the returned owner through synchronous link and callback teardown.
    unsafe { LINKS.register(c_str!("miwill"), &link, &device, &ethtool) }
}

/// A MiWiLL link found by name, configured under RTNL.
pub(crate) struct Device<'a> {
    link: &'a Priv,
    rtnl: &'a Rtnl,
}

fn name(bytes: &[u8; 16]) -> Result<&CStr> {
    if bytes[15] != 0 {
        return Err(EINVAL);
    }
    let len = bytes.iter().position(|byte| *byte == 0).ok_or(EINVAL)?;
    CStr::from_bytes_with_nul(&bytes[..=len]).map_err(|_| EINVAL)
}

impl<'a> Device<'a> {
    pub(super) fn lookup(rtnl: &'a Rtnl, bytes: &[u8; 16]) -> Option<Self> {
        let dev = rtnl.lookup(name(bytes).ok()?)?;
        let link = LINKS.private(dev)?;
        Some(Self {
            // SAFETY: The device has this kind and RTNL keeps it registered for the borrow.
            link: unsafe { link.as_ref() },
            rtnl,
        })
    }

    pub(crate) fn enable(&self, enabled: bool) -> Result {
        let dev = self.link.device();
        // SAFETY: RTNL retains the live device and serializes open and close.
        unsafe {
            if enabled {
                return to_result(bindings::dev_open(dev.as_ptr(), ptr::null_mut()));
            }
            if dev.state().flags & UP != 0 {
                bindings::dev_close(dev.as_ptr());
            } else {
                // Stock runs the stop path on a link that is already down too.
                stop(self.rtnl, self.link);
            }
        }
        Ok(())
    }

    pub(crate) fn mode(&self, bytes: &[u8; 16]) -> Result {
        self.link.link.mode.select(name(bytes)?.as_bytes())
    }

    pub(crate) fn gateway(&self, address: &[u8; 6]) {
        self.link.link.set_gateway(address);
    }

    pub(crate) fn attach(&self, bytes: &[u8; 16], band: u8) -> Result {
        let lower = self.rtnl.lookup(name(bytes)?).ok_or(ENXIO)?;
        attach_port(self.rtnl, self.link, lower, band)
    }
}

fn lower_state(rtnl: &Rtnl, port: &Port, up: bool, enabled: bool) {
    port.set_linkup(up);
    port.lower().lower_state_changed(rtnl, up, enabled);
}

fn refresh_carrier(rtnl: &Rtnl, link: &Priv) {
    link.device().set_carrier(link.ports.any_txable(rtnl));
}

fn set_mtu(_rtnl: &Rtnl, dev: NetDevice<'_>, mtu: i32) -> i32 {
    // SAFETY: RTNL is held and the device is live.
    unsafe { bindings::dev_set_mtu(dev.as_ptr(), mtu) }
}

fn promiscuity(_rtnl: &Rtnl, dev: NetDevice<'_>, inc: i32) -> i32 {
    // SAFETY: RTNL is held and the device is live.
    unsafe { bindings::dev_set_promiscuity(dev.as_ptr(), inc) }
}

fn allmulti(_rtnl: &Rtnl, dev: NetDevice<'_>, inc: i32) -> i32 {
    // SAFETY: RTNL is held and the device is live.
    unsafe { bindings::dev_set_allmulti(dev.as_ptr(), inc) }
}

/// Detaches a published port and frees it.
///
/// # Safety
/// `port` is published in its link's list and the caller holds RTNL.
unsafe fn drop_port(rtnl: &Rtnl, port: NonNull<Port>) {
    // SAFETY: A published port stays live until it is freed below.
    let entry = unsafe { port.as_ref() };
    let link = entry.link();
    let upper = link.device();
    let lower = entry.lower();
    let orig_mtu = entry.orig_mtu();
    link.ports.remove(rtnl, entry);
    lower_state(rtnl, entry, false, false);
    // Unregistering waits for a network grace period, which drains the readers of the port.
    // If the handler is not ours, nothing was unregistered, so wait here instead.
    if rx_handler::unregister::<Receive>(rtnl, lower).is_none() {
        synchronize_net();
    }
    let flags = upper.state().flags;
    // SAFETY: RTNL is held. The port still holds its reference to the lower device until the
    // put, and no reader can reach the port when it is freed.
    unsafe {
        lower.update_priv_flags(rtnl, 0, TEAM_PORT);
        if flags & ALLMULTI != 0 {
            bindings::dev_set_allmulti(lower.as_ptr(), -1);
        }
        if flags & PROMISC != 0 {
            bindings::dev_set_promiscuity(lower.as_ptr(), -1);
        }
        bindings::dev_uc_unsync(lower.as_ptr(), upper.as_ptr());
        bindings::dev_mc_unsync(lower.as_ptr(), upper.as_ptr());
        bindings::dev_set_mtu(lower.as_ptr(), orig_mtu as i32);
        bindings::netdev_put(lower.as_ptr());
        Port::free(port);
        bindings::netdev_change_features(upper.as_ptr());
    }
    refresh_carrier(rtnl, link);
}

/// Detaches every port of a link.
fn drop_ports(rtnl: &Rtnl, link: &Priv) {
    while let Some(port) = link.ports.first(rtnl) {
        // SAFETY: The first port is published and RTNL is held.
        unsafe { drop_port(rtnl, port) };
    }
}

fn attach_port(rtnl: &Rtnl, link: &Priv, lower: NetDevice<'_>, band: u8) -> Result {
    let upper = link.device();
    let state = lower.state();
    if !(1..=2).contains(&band)
        || lower.as_ptr() == upper.as_ptr()
        || state.type_ != ARPHRD_ETHER as u16
        || state.addr_len != 6
        || state.flags & net_device_flags_IFF_LOOPBACK != 0
        || LINKS.private(lower).is_some()
    {
        return Err(EINVAL);
    }
    if state.priv_flags & TEAM_PORT != 0 || rx_handler::occupied(rtnl, lower) {
        return Err(EBUSY);
    }
    let port = Port::new(upper, lower, state.mtu)?;
    let upper_state = upper.state();
    let mut mtu_changed = false;
    let mut rx_bound = false;
    let mut promisc = false;
    let status = (|| {
        to_result(set_mtu(rtnl, lower, upper_state.mtu as i32))?;
        mtu_changed = true;
        // SAFETY: The port stays allocated until unregistration drains the handler, and the
        // handler code lives until module exit, after every link is gone.
        unsafe { rx_handler::register::<Receive>(rtnl, lower, port) }?;
        rx_bound = true;
        if upper_state.flags & PROMISC != 0 {
            to_result(promiscuity(rtnl, lower, 1))?;
            promisc = true;
        }
        if upper_state.flags & ALLMULTI != 0 {
            to_result(allmulti(rtnl, lower, 1))?;
        }
        Ok(())
    })();
    if let Err(error) = status {
        if promisc {
            promiscuity(rtnl, lower, -1);
        }
        if rx_bound && rx_handler::unregister::<Receive>(rtnl, lower).is_none() {
            synchronize_net();
        }
        if mtu_changed {
            set_mtu(rtnl, lower, state.mtu as i32);
        }
        // SAFETY: The port was never published and its RX handler, if any, is drained.
        unsafe { Port::free(port) };
        return Err(error);
    }
    // SAFETY: RTNL is held and both devices are live. The port takes the lower reference.
    // The registered port stays live until drop_port frees it under RTNL.
    let published = unsafe {
        if upper_state.features & LRO == 0 {
            bindings::dev_disable_lro(lower.as_ptr());
        }
        bindings::netdev_get(lower.as_ptr());
        lower.update_priv_flags(rtnl, TEAM_PORT, 0);
        bindings::netdev_lock_addresses(upper.as_ptr());
        bindings::dev_uc_sync_multiple(lower.as_ptr(), upper.as_ptr());
        bindings::dev_mc_sync_multiple(lower.as_ptr(), upper.as_ptr());
        bindings::netdev_unlock_addresses(upper.as_ptr());
        port.as_ref()
    };
    link.ports.push(rtnl, port);
    lower_state(rtnl, published, lower.oper_up(), true);
    refresh_carrier(rtnl, link);
    link.link
        .set_port_mac(band, &lower.ethernet_address().unwrap_or_default());
    // SAFETY: RTNL is held and the upper device is live.
    unsafe { bindings::netdev_change_features(upper.as_ptr()) };
    Ok(())
}

pub(super) struct Events;

impl Observer for Events {
    fn event(&self, event: c_ulong, dev: NetDevice<'_>) -> i32 {
        let event = event as u32;
        if !matches!(
            event,
            NETDEV_UP | NETDEV_CHANGE | NETDEV_DOWN | NETDEV_UNREGISTER
        ) {
            return NOTIFY_DONE as i32;
        }
        // SAFETY: These notifications run under RTNL. The registered RX data identifies the
        // published MiWiLL port until this callback detaches it.
        unsafe {
            Rtnl::in_callback(|rtnl| {
                let Some(port) = rx_handler::data::<Receive>(rtnl, dev) else {
                    return;
                };
                let entry = port.as_ref();
                match event {
                    NETDEV_UP | NETDEV_CHANGE if dev.oper_up() => {
                        lower_state(rtnl, entry, true, true);
                        refresh_carrier(rtnl, entry.link());
                    }
                    NETDEV_DOWN => {
                        lower_state(rtnl, entry, false, true);
                        refresh_carrier(rtnl, entry.link());
                    }
                    NETDEV_UNREGISTER => drop_port(rtnl, port),
                    _ => (),
                }
            });
        }
        NOTIFY_DONE as i32
    }
}

unsafe extern "C" fn setup(dev: *mut net_device) {
    let config = EtherConfig {
        hw_features: (lunar_device_constants_LUNAR_FEATURE_GSO_ENCAP
            | lunar_device_constants_LUNAR_FEATURE_GSO_UDP_L4) as u64,
        features: lunar_device_constants_LUNAR_FEATURE_GRO as u64,
        priv_set: (netdev_priv_flags_IFF_TEAM
            | netdev_priv_flags_IFF_NO_QUEUE
            | netdev_priv_flags_IFF_UNICAST_FLT
            | netdev_priv_flags_IFF_LIVE_ADDR_CHANGE) as u64,
        priv_clear: (netdev_priv_flags_IFF_XMIT_DST_RELEASE | netdev_priv_flags_IFF_TX_SKB_SHARING)
            as u64,
        flags_set: net_device_flags_IFF_NOARP,
        flags_clear: net_device_flags_IFF_BROADCAST | net_device_flags_IFF_MULTICAST,
        max_mtu: lunar_device_constants_LUNAR_ETH_MAX_MTU as u32,
        lltx: true,
        netns_immutable: true,
    };
    // SAFETY: A setup callback owns this unpublished device allocated with LINKS' private size.
    unsafe {
        let dev = NetDevice::from_raw(dev);
        dev.setup_ether(&config);
        LINKS.install(dev);
    }
}

unsafe extern "C" fn validate(
    tb: *mut *mut nlattr,
    _: *mut *mut nlattr,
    _: *mut netlink_ext_ack,
) -> i32 {
    // SAFETY: Rtnetlink provides the parsed IFLA array and validated attribute storage.
    unsafe {
        let address = *tb.add(lunar_device_constants_LUNAR_IFLA_ADDRESS as usize);
        if address.is_null() {
            return 0;
        }
        if usize::from((*address).nla_len) != size_of::<nlattr>() + 6 {
            return EINVAL.to_errno();
        }
        let mac = address.add(1).cast::<[u8; 6]>().read_unaligned();
        if mac[0] & 1 != 0 || mac == [0; 6] {
            -(bindings::EADDRNOTAVAIL as i32)
        } else {
            0
        }
    }
}

unsafe extern "C" fn init_link(dev: *mut net_device) -> i32 {
    // SAFETY: The kernel calls ndo_init under RTNL with this setup's private area exclusively
    // unpublished and sized for Priv. ndo_uninit shuts the timer down.
    unsafe {
        let owner = NetDevice::from_raw(dev).private::<Priv>();
        owner.write(Priv {
            timer: Opaque::uninit(),
            dev: AtomicPtr::new(dev),
            link: Link::new(),
            ports: PortList::new(),
        });
        Timer::init(owner, c_str!("&miw->timer"), &TIMER_KEY);
    }
    0
}

unsafe extern "C" fn uninit_link(dev: *mut net_device) {
    // SAFETY: The device is fully initialized and RTNL serializes ndo_uninit with port updates.
    // The timer is stopped permanently before the private area can be released.
    unsafe {
        Rtnl::in_callback(|rtnl| {
            let link = Priv::of(dev);
            link.link.set_running(false);
            link.timer().shutdown_sync();
            drop_ports(rtnl, link);
            link.link.mode.clear(synchronize_net);
        });
    }
}

unsafe extern "C" fn open_link(dev: *mut net_device) -> i32 {
    // SAFETY: ndo_open runs under RTNL on an initialized MiWiLL device.
    let link = unsafe { Priv::of(dev) };
    link.device().set_carrier(true);
    if !link.link.running() {
        link.link.reset_requests();
        link.link.set_running(true);
        link.timer().arm_after(2 * CONFIG_HZ as c_ulong);
    }
    0
}

/// Stops a link: management subtype 3, carrier off, every port detached and the mode cleared.
fn stop(rtnl: &Rtnl, link: &Priv) {
    // Clearing running before deleting the timer prevents rearming, and the synchronous delete
    // drains any callback that saw the old value.
    link.link.set_running(false);
    link.timer().delete_sync();
    datapath::management(link, 3);
    link.device().set_carrier(false);
    drop_ports(rtnl, link);
    link.link.mode.clear(synchronize_net);
}

/// Waits for a network grace period. Callers hold RTNL in sleepable context.
fn synchronize_net() {
    // SAFETY: Sleepable process context, where waiting for a grace period is allowed.
    unsafe { bindings::synchronize_net() };
}

unsafe extern "C" fn stop_link(dev: *mut net_device) -> i32 {
    // SAFETY: The kernel calls ndo_stop under RTNL on an initialized MiWiLL device.
    unsafe { Rtnl::in_callback(|rtnl| stop(rtnl, Priv::of(dev))) };
    0
}

unsafe extern "C" fn change_mtu(dev: *mut net_device, mtu: i32) -> i32 {
    // SAFETY: ndo_change_mtu runs under RTNL on an initialized MiWiLL device, with a validated
    // MTU.
    unsafe {
        Rtnl::in_callback(|rtnl| {
            let link = Priv::of(dev);
            let device = link.device();
            for port in link.ports.iter_rtnl(rtnl) {
                let ret = set_mtu(rtnl, port.lower(), mtu);
                if ret != 0 {
                    for prior in link
                        .ports
                        .iter_rtnl(rtnl)
                        .take_while(|prior| !ptr::eq(*prior, port))
                    {
                        set_mtu(rtnl, prior.lower(), device.state().mtu as i32);
                    }
                    return ret;
                }
            }
            device.store_mtu(rtnl, mtu as u32);
            0
        })
    }
}

unsafe extern "C" fn change_rx_flags(dev: *mut net_device, change: i32) {
    // SAFETY: Every caller holds RTNL: flag changes take it, and the address-list path that
    // does not (__dev_set_promiscuity from __dev_set_rx_mode) is skipped because setup sets
    // IFF_UNICAST_FLT. So no port is detached and freed while the loop runs, and every lower
    // device is live. Stock makes no RTNL assertion here, so this callback does not take an
    // Rtnl token.
    unsafe {
        let link = Priv::of(dev);
        let flags = link.device().state().flags;
        let mut next = link.ports.head();
        while let Some(port) = next.as_ref() {
            if change as u32 & PROMISC != 0 {
                bindings::dev_set_promiscuity(
                    port.lower().as_ptr(),
                    if flags & PROMISC != 0 { 1 } else { -1 },
                );
            }
            if change as u32 & ALLMULTI != 0 {
                bindings::dev_set_allmulti(
                    port.lower().as_ptr(),
                    if flags & ALLMULTI != 0 { 1 } else { -1 },
                );
            }
            next = port.next();
        }
    }
}

unsafe extern "C" fn set_rx_mode(dev: *mut net_device) {
    let rcu = rcu::read_lock();
    // SAFETY: The caller holds the upper address-list lock on an initialized MiWiLL device.
    // RCU retains all traversed ports and their lower devices.
    unsafe {
        for port in Priv::of(dev).ports.iter(&rcu) {
            bindings::dev_uc_sync_multiple(port.lower().as_ptr(), dev);
            bindings::dev_mc_sync_multiple(port.lower().as_ptr(), dev);
        }
    }
}

unsafe extern "C" fn fix_features(dev: *mut net_device, mask: u64) -> u64 {
    let mut features = (mask & !(lunar_device_constants_LUNAR_FEATURE_ONE_FOR_ALL as u64))
        | lunar_device_constants_LUNAR_FEATURE_ALL_FOR_ALL as u64;
    let rcu = rcu::read_lock();
    // SAFETY: The callback runs on an initialized MiWiLL device. RCU protects traversal and
    // lower references.
    unsafe {
        for port in Priv::of(dev).ports.iter(&rcu) {
            features =
                bindings::netdev_increment_features(features, port.lower().state().features, mask);
        }
        bindings::netdev_tso_features(features, mask)
    }
}

unsafe extern "C" fn select_queue(
    dev: *mut net_device,
    skb: *mut sk_buff,
    _: *mut net_device,
) -> u16 {
    // SAFETY: ndo_select_queue owns the skb's queue metadata and the device is live.
    unsafe { NetDevice::from_raw(dev).select_rx_queue(skb) }
}

unsafe extern "C" fn change_carrier(dev: *mut net_device, carrier: bool) -> i32 {
    // SAFETY: The kernel retains this registered device through the callback.
    unsafe { NetDevice::from_raw(dev) }.set_carrier(carrier);
    0
}

unsafe extern "C" fn features_check(_: *mut sk_buff, _: *mut net_device, features: u64) -> u64 {
    features
        & !((lunar_device_constants_LUNAR_FEATURE_GSO_MASK
            | lunar_device_constants_LUNAR_FEATURE_CSUM_MASK
            | lunar_device_constants_LUNAR_FEATURE_HW_VLAN_TX) as u64)
}

unsafe extern "C" fn drvinfo(_: *mut net_device, info: *mut ethtool_drvinfo) {
    // SAFETY: Ethtool supplies exclusive, initialized writable driver-info storage.
    netdev::driver_info(unsafe { &mut *info }, c_str!("miwill"), c_str!("1.0"));
}

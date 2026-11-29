// SPDX-License-Identifier: GPL-2.0

//! Ownership of transmit and receive socket buffers.

use crate::{
    bindings,
    netdev::Device, //
};
use core::{
    marker::PhantomData,
    mem::ManuallyDrop,
    ptr::{
        self,
        NonNull, //
    }, //
};

/// A callback-scoped view of an skb. Packet contents are read through checked copies.
#[derive(Clone, Copy)]
pub struct Skb<'a>(NonNull<bindings::sk_buff>, PhantomData<&'a ()>);

impl<'a> Skb<'a> {
    /// # Safety
    /// The descriptor and packet remain live and unchanged by other users for this borrow.
    pub unsafe fn from_raw(skb: *mut bindings::sk_buff) -> Self {
        // SAFETY: The callback or owning descriptor supplies a live skb.
        Self(unsafe { NonNull::new_unchecked(skb) }, PhantomData)
    }

    /// Packet length including fragments.
    pub fn len(self) -> u32 {
        // SAFETY: The view retains a live descriptor.
        unsafe { (*self.0.as_ptr()).len }
    }

    /// Whether the packet has zero bytes.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Current headroom in bytes.
    pub fn headroom(self) -> usize {
        // SAFETY: Both pointers are in the linear head allocation. The skb retains it.
        unsafe {
            let skb = self.0.as_ptr();
            (*skb).data.offset_from((*skb).head) as usize
        }
    }

    /// Reads bytes from linear or fragmented packet data.
    pub fn copy_bits(self, offset: u32, out: &mut [u8]) -> bool {
        if offset > i32::MAX as u32
            || out.len() > i32::MAX as usize
            || u64::from(offset) + out.len() as u64 > u64::from(self.len())
        {
            return false;
        }
        // SAFETY: The bounds are checked and the destination holds exactly out.len() bytes.
        unsafe {
            bindings::skb_copy_bits(
                self.0.as_ptr(),
                offset as i32,
                out.as_mut_ptr().cast(),
                out.len() as i32,
            ) == 0
        }
    }

    /// The protocol in host byte order.
    pub fn protocol(self) -> u16 {
        // SAFETY: The skb descriptor is live.
        unsafe { bindings::skb_protocol(self.0.as_ptr()) }
    }

    /// The packet type, such as `PACKET_MULTICAST`.
    pub fn packet_type(self) -> u8 {
        // SAFETY: The skb descriptor is live.
        unsafe { bindings::skb_packet_type(self.0.as_ptr()) }
    }

    /// The current mark.
    pub fn mark(self) -> u32 {
        // SAFETY: The skb descriptor is live.
        unsafe { bindings::skb_mark(self.0.as_ptr()) }
    }

    /// Checks that a complete Ethernet MAC header immediately precedes the current data.
    pub fn has_ether_header(self) -> bool {
        // SAFETY: The helper checks validity and headroom before computing the header.
        unsafe { bindings::skb_has_ether_header(self.0.as_ptr()) }
    }

    pub(crate) fn device_ptr(self) -> *mut bindings::net_device {
        // SAFETY: The skb is live. The caller decides how to retain the associated device.
        unsafe { bindings::skb_dev(self.0.as_ptr()).cast_mut() }
    }
}

/// One owned skb reference with an exclusively writable descriptor. Packet data can be cloned.
/// The destructor uses `dev_kfree_skb_any` so it is valid in interrupt context as well.
pub struct OwnedSkb(NonNull<bindings::sk_buff>);

impl OwnedSkb {
    /// # Safety
    /// The caller transfers its reference and exclusive access to this live descriptor.
    pub unsafe fn from_raw(skb: NonNull<bindings::sk_buff>) -> Self {
        Self(skb)
    }

    /// Allocates an empty skb with the device's RX headroom, using atomic allocation.
    ///
    /// # Safety
    /// The caller must retain the device until the skb is freed or reassigned.
    pub unsafe fn allocate(device: Device<'_>, tailroom: u32) -> Option<Self> {
        // SAFETY: The device is live and the allocation transfers a new private descriptor.
        NonNull::new(unsafe {
            bindings::__netdev_alloc_skb(device.as_ptr(), tailroom, bindings::GFP_ATOMIC)
        })
        .map(Self)
    }

    /// Transfers the owned reference to the caller.
    pub fn into_raw(self) -> *mut bindings::sk_buff {
        ManuallyDrop::new(self).0.as_ptr()
    }

    /// Borrows packet metadata and bytes.
    pub fn view(&self) -> Skb<'_> {
        Skb(self.0, PhantomData)
    }

    /// Clones the descriptor with `GFP_ATOMIC`, sharing the packet data.
    pub fn try_clone(&mut self) -> Option<Self> {
        // SAFETY: The descriptor is live and uniquely borrowed for skb_clone's updates.
        NonNull::new(unsafe { bindings::skb_clone(self.0.as_ptr(), bindings::GFP_ATOMIC) })
            .map(Self)
    }

    /// Copies the descriptor and packet data with `GFP_ATOMIC`.
    pub fn try_copy(&self) -> Option<Self> {
        // SAFETY: The skb is live during the kernel's read-only copy.
        NonNull::new(unsafe { bindings::skb_copy(self.0.as_ptr(), bindings::GFP_ATOMIC) }).map(Self)
    }

    /// Pulls `linear` bytes into the head and makes the header writable with `headroom` spare.
    pub fn prepare_head(&mut self, linear: u32, headroom: u32) -> bool {
        // SAFETY: The helper can replace the head because the descriptor is exclusively owned.
        unsafe { bindings::skb_make_head(self.0.as_ptr(), linear, headroom) }
    }

    /// Prepends initialized bytes after checking that the header has enough headroom.
    ///
    /// # Safety
    /// The destination header bytes must be exclusively writable, e.g. after `prepare_head`.
    pub unsafe fn push(&mut self, bytes: &[u8]) -> bool {
        if bytes.len() > self.view().headroom()
            || bytes.len() > (u32::MAX - self.view().len()) as usize
        {
            return false;
        }
        // SAFETY: Headroom and length are checked and the caller guarantees write permission.
        unsafe {
            let dest = bindings::skb_push(self.0.as_ptr(), bytes.len() as u32);
            ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
        }
        true
    }

    /// Removes linear bytes and updates the receive checksum.
    pub fn pull_rcsum(&mut self, len: u32) -> bool {
        // SAFETY: The exclusive descriptor contains the current fragment length.
        let nonlinear = unsafe { (*self.0.as_ptr()).data_len };
        if len > self.view().len() - nonlinear {
            return false;
        }
        // SAFETY: Removing at most the linear length keeps the checksum read in bounds.
        unsafe { bindings::skb_pull_rcsum(self.0.as_ptr(), len) };
        true
    }

    /// Appends bytes to a freshly allocated or exclusively writable linear tail.
    ///
    /// # Safety
    /// The caller must ensure this skb's data is writable.
    pub unsafe fn append(&mut self, bytes: &[u8]) -> bool {
        let skb = self.0.as_ptr();
        // SAFETY: This is the exclusive descriptor. Do not auto-linearize a fragmented tail.
        let tailroom = unsafe {
            if (*skb).data_len != 0 {
                return false;
            }
            (*skb).end - (*skb).tail
        };
        if bytes.len() > tailroom as usize {
            return false;
        }
        // SAFETY: Tailroom is checked, the skb is linear, and the caller guarantees writes.
        unsafe {
            let dest = bindings::skb_put(skb, bytes.len() as u32);
            ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
        }
        true
    }

    /// Copies bytes into the linear head. `offset` may be negative for bytes before data.
    ///
    /// # Safety
    /// The written bytes must be exclusively writable. This is a byte copy and may overwrite
    /// only those packet/header bytes owned by the driver.
    pub unsafe fn write_head(&mut self, offset: i32, bytes: &[u8]) -> bool {
        let skb = self.0.as_ptr();
        // SAFETY: The descriptor is exclusive and data_len is never larger than len.
        let linear = unsafe { (*skb).len - (*skb).data_len };
        if (offset < 0 && offset.unsigned_abs() as usize > self.view().headroom())
            || i64::from(offset) + bytes.len() as i64 > i64::from(linear)
        {
            return false;
        }
        // SAFETY: The checked range is in the linear head. The caller grants write permission.
        unsafe {
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                (*skb).data.offset(offset as isize),
                bytes.len(),
            )
        };
        true
    }

    /// Copies bytes from the current headroom into a caller-owned array.
    ///
    /// # Safety
    /// The requested headroom must have been initialized by the stack or driver.
    pub unsafe fn read_headroom<const N: usize>(&self, offset: usize) -> Option<[u8; N]> {
        if offset < N || offset > self.view().headroom() {
            return None;
        }
        let mut data = [0; N];
        // SAFETY: The headroom range is in bounds. Copy as raw bytes into initialized storage.
        unsafe {
            ptr::copy_nonoverlapping((*self.0.as_ptr()).data.sub(offset), data.as_mut_ptr(), N)
        };
        Some(data)
    }

    /// Sets the packet's protocol in host byte order.
    pub fn set_protocol(&mut self, protocol: u16) {
        // SAFETY: The descriptor is exclusive.
        unsafe { bindings::skb_set_protocol(self.0.as_ptr(), protocol) };
    }

    /// Sets priority for qdisc classification.
    pub fn set_priority(&mut self, priority: u32) {
        // SAFETY: The descriptor is exclusive. The union's header layout contains this field.
        unsafe {
            (*self.0.as_ptr())
                .__bindgen_anon_4
                .headers
                .as_mut()
                .priority = priority
        };
    }

    /// Sets the given mark bits.
    pub fn or_mark(&mut self, mark: u32) {
        // SAFETY: The descriptor is exclusive.
        unsafe { bindings::skb_or_mark(self.0.as_ptr(), mark) };
    }

    /// Updates header offsets relative to data.
    ///
    /// # Safety
    /// All three offsets must designate valid packet offsets with MAC at or before network.
    pub unsafe fn set_headers(&mut self, mac: i32, network: i32, transport: i32, mac_len: bool) {
        // SAFETY: The descriptor is exclusive, and the caller validates the packet offsets.
        unsafe { bindings::skb_reset_headers(self.0.as_ptr(), mac, network, transport, mac_len) };
    }

    /// Resets the MAC header offset to data and recomputes its length.
    ///
    /// # Safety
    /// The network header offset must already be valid and at or after data.
    pub unsafe fn reset_mac(&mut self) {
        // SAFETY: The descriptor is exclusive and the network header is already valid.
        unsafe { bindings::skb_reset_mac(self.0.as_ptr()) };
    }

    /// Clears RX offload metadata while retaining a complete software checksum.
    pub fn clear_rx_checksum(&mut self) {
        // SAFETY: The descriptor is exclusive.
        unsafe { bindings::skb_clear_rx_csum(self.0.as_ptr()) };
    }

    /// Assigns a new receive device before `RX_HANDLER_ANOTHER` or `netif_rx`.
    ///
    /// # Safety
    /// The caller must keep the device live through reuse or handoff of this skb.
    pub unsafe fn set_device(&mut self, dev: Device<'_>) {
        // SAFETY: The exclusive descriptor may be redirected to the retained device.
        unsafe { bindings::skb_set_dev(self.0.as_ptr(), dev.as_ptr()) };
    }

    /// Submits an RX skb. The receive stack takes ownership for every return status.
    ///
    /// # Safety
    /// The caller must prepare receive metadata and retain the assigned device through handoff.
    pub unsafe fn reinject(self) -> i32 {
        // SAFETY: The caller has prepared the receive packet and it transfers once.
        unsafe { bindings::netif_rx(self.into_raw()) }
    }

    /// Releases an RX packet with `kfree_skb` from normal RX context.
    pub fn free_rx(self) {
        // SAFETY: The owned reference is released exactly once.
        unsafe { bindings::skb_free(self.into_raw(), false) };
    }

    /// Releases a successfully consumed packet reference.
    pub fn consume(self) {
        // SAFETY: consume_skb takes the owned reference exactly once.
        unsafe { bindings::consume_skb(self.into_raw()) };
    }
}

impl Drop for OwnedSkb {
    fn drop(&mut self) {
        // SAFETY: This type owns the skb reference and has not handed it off.
        unsafe { bindings::skb_free(self.0.as_ptr(), true) };
    }
}

/// A callback-owned RX reference. The skb descriptor itself may be shared with another user.
pub struct RxSkb<'a>(
    NonNull<*mut bindings::sk_buff>,
    PhantomData<&'a mut *mut bindings::sk_buff>,
);

impl<'a> RxSkb<'a> {
    /// # Safety
    /// This is the live, exclusively accessible receive-stack slot for the callback.
    pub(crate) unsafe fn from_slot(slot: *mut *mut bindings::sk_buff) -> Self {
        // SAFETY: The callback contract supplies a non-null slot.
        Self(unsafe { NonNull::new_unchecked(slot) }, PhantomData)
    }

    /// Views the current skb before making its descriptor writable.
    pub fn view(&self) -> Skb<'_> {
        // SAFETY: This type holds the stack slot and the stack supplies a live skb in it.
        unsafe { Skb::from_raw(*self.0.as_ptr()) }
    }

    /// Transfers this receive reference after unsharing its descriptor. A failed allocation
    /// consumes the original reference and leaves the stack slot empty.
    pub fn unshare(self) -> Option<OwnedSkb> {
        // SAFETY: The receive slot is exclusive, including its one skb reference. share_check
        // leaves a private descriptor on success, releasing the old reference if needed.
        unsafe {
            let skb = self.0.as_ptr().replace(ptr::null_mut());
            NonNull::new(bindings::skb_unshare_descriptor(skb)).map(OwnedSkb)
        }
    }

    pub(crate) fn keep(self) {
        core::mem::forget(self);
    }
}

impl Drop for RxSkb<'_> {
    fn drop(&mut self) {
        // SAFETY: This is the RX stack's exclusive slot. If populated it owns one reference.
        unsafe {
            let skb = self.0.as_ptr().replace(ptr::null_mut());
            if !skb.is_null() {
                bindings::skb_free(skb, false);
            }
        }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Batch registration and access to packet data in the network read-side section.

use super::{
    Family,
    Packet,
    Point,
    Registration,
    Socket,
    Verdict, //
};
use crate::bindings;
use crate::ffi::c_void;
use core::{
    marker::PhantomData,
    ptr::NonNull, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

/// One IPv4 or IPv6 hook in a batch.
pub struct HookSpec {
    /// The protocol family.
    pub family: Family,
    /// The position in the network stack.
    pub point: Point,
    /// Execution order within the hook point, lowest first.
    pub priority: i32,
}

type Operations = KVec<bindings::nf_hook_ops>;
type Receive = fn(Packet<'_>, HookState<'_>) -> Verdict;

/// Distinguishes the aligned Rust allocation from the aligned native registration handle.
const BATCH_TAG: usize = 1;
const _: () = assert!(core::mem::align_of::<Operations>() > BATCH_TAG);

/// # Safety
/// The handle owns a live native registration or a tagged Rust batch. Call at most once.
pub(super) unsafe fn drop_batch(handle: NonNull<c_void>) -> bool {
    let tagged = handle.as_ptr();
    if tagged.addr() & BATCH_TAG == 0 {
        return false;
    }
    let raw = tagged.wrapping_byte_sub(BATCH_TAG).cast::<Operations>();
    // SAFETY: The tag identifies the unique allocation returned by batch registration.
    let ops = unsafe { KBox::from_raw(raw) };
    // SAFETY: The owner retains the unchanged table through unregistration and callback drain.
    unsafe {
        bindings::nf_unregister_net_hooks(
            &raw mut bindings::init_net,
            ops.as_ptr(),
            ops.len() as u32,
        );
        bindings::synchronize_net();
    }
    true
}

impl Registration {
    /// Registers a batch in the initial network namespace in process context.
    ///
    /// # Safety
    /// The callback code and its state must live until this owner is dropped, including on
    /// module unload. Do not leak the owner or drop it from a hook. The callback must not sleep.
    pub unsafe fn batch<const N: usize>(
        _module: &ThisModule,
        specs: [HookSpec; N],
        receive: Receive,
    ) -> Result<Self> {
        let count = u32::try_from(N).map_err(|_| EINVAL)?;
        if count == 0 {
            return Err(EINVAL);
        }
        let mut ops = Operations::new();
        for spec in specs {
            ops.push(
                bindings::nf_hook_ops {
                    hook: Some(run),
                    priv_: receive as *const () as *mut c_void,
                    pf: spec.family as u8,
                    hooknum: spec.point as u32,
                    priority: spec.priority,
                    ..Default::default()
                },
                GFP_KERNEL,
            )?;
        }
        let ops = KBox::new(ops, GFP_KERNEL)?;
        // SAFETY: The complete table is initialized and pinned in its heap buffer. On failure
        // netfilter removes the partial registration and we wait before freeing the table.
        unsafe {
            if let Err(error) = to_result(bindings::nf_register_net_hooks(
                &raw mut bindings::init_net,
                ops.as_ptr(),
                count,
            )) {
                bindings::synchronize_net();
                return Err(error);
            }
        }
        let tagged = KBox::into_raw(ops)
            .cast::<c_void>()
            .wrapping_byte_add(BATCH_TAG);
        Ok(Self(
            NonNull::new(tagged).expect("tagged allocation is nonnull"),
        ))
    }
}

/// # Safety
/// Netfilter supplies a live skb, hook state, and the exact registered callback pointer.
unsafe extern "C" fn run(
    private: *mut c_void,
    skb: *mut bindings::sk_buff,
    state: *const bindings::nf_hook_state,
) -> u32 {
    // SAFETY: The registered hook determines the family and preserves the function pointer.
    let (state, receive) = unsafe {
        (
            &*state,
            core::mem::transmute::<*mut c_void, Receive>(private),
        )
    };
    let family = match state.pf {
        2 => Family::Ipv4,
        10 => Family::Ipv6,
        _ => return Verdict::Accept as u32,
    };
    receive(
        Packet {
            skb: skb.cast(),
            family,
            _scope: PhantomData,
        },
        HookState { raw: state },
    ) as u32
}

/// A zero-padded, callback-local snapshot of a network device name.
pub type InterfaceName = [u8; bindings::IFNAMSIZ as usize];

/// The hook point and interface identities for a batch callback.
pub struct HookState<'a> {
    raw: &'a bindings::nf_hook_state,
}

impl HookState<'_> {
    /// The current hook point.
    pub fn point(&self) -> Option<Point> {
        match self.raw.hook {
            0 => Some(Point::PreRouting),
            1 => Some(Point::Input),
            3 => Some(Point::Output),
            4 => Some(Point::PostRouting),
            _ => None,
        }
    }

    /// Snapshot of the hook's ingress or egress device, if present.
    pub fn device_name(&self, output: bool) -> Option<InterfaceName> {
        let device = if output { self.raw.out } else { self.raw.in_ };
        // SAFETY: Netfilter pins the interfaces through this callback.
        unsafe { interface_name(device) }
    }
}

/// # Safety
/// The device must be null or live through the name snapshot.
unsafe fn interface_name(device: *const bindings::net_device) -> Option<InterfaceName> {
    if device.is_null() {
        return None;
    }
    let mut name = [0; bindings::IFNAMSIZ as usize];
    // SAFETY: The device is live and the buffer has IFNAMSIZ writable bytes.
    unsafe { bindings::netdev_name(device, name.as_mut_ptr()) };
    Some(name)
}

impl Packet<'_> {
    /// Total skb length, including non-linear fragments.
    pub fn len(&self) -> u32 {
        // SAFETY: Netfilter retains this skb and its metadata during the hook.
        unsafe { bindings::skb_len(self.skb) }
    }

    /// Whether the skb contains no data.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Offset from `skb->data` to the network header, when within the skb data.
    pub fn network_offset(&self) -> Option<u32> {
        // SAFETY: The skb and its metadata remain live throughout the callback.
        let offset = unsafe { bindings::skb_network_offset(self.skb.cast()) };
        let offset = u32::try_from(offset).ok()?;
        (offset <= self.len()).then_some(offset)
    }

    /// Copies data at a nonnegative data-relative offset, including non-linear fragments.
    pub fn copy_bits(&self, offset: u32, out: &mut [u8]) -> Result {
        let count = u32::try_from(out.len()).map_err(|_| EINVAL)?;
        let end = offset.checked_add(count).ok_or(EINVAL)?;
        if end > self.len() || end > i32::MAX as u32 {
            return Err(EINVAL);
        }
        // SAFETY: The skb is live, the range is within its data, and the slice is writable.
        to_result(unsafe {
            bindings::skb_copy_bits(
                self.skb.cast(),
                offset as i32,
                out.as_mut_ptr().cast(),
                count as i32,
            )
        })
    }

    /// Copies a fixed-size field at a network-header-relative offset.
    pub fn read<const N: usize>(&self, offset: usize) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        let start = self
            .network_offset()?
            .checked_add(offset.try_into().ok()?)?;
        self.copy_bits(start, &mut bytes).ok()?;
        Some(bytes)
    }

    /// Reads the skb mark.
    pub fn mark(&self) -> u32 {
        // SAFETY: This hook owns access to the skb metadata during its invocation.
        unsafe { bindings::skb_mark(self.skb.cast()) }
    }

    /// Whether the skb carries a generic segmentation offload packet.
    pub fn is_gso(&self) -> bool {
        // SAFETY: The skb and its shared info remain live throughout the callback.
        unsafe { bindings::skb_is_gso(self.skb.cast()) }
    }

    /// The full socket associated with this skb, including a listener pinned by a request.
    pub fn full_socket(&self) -> Option<Socket<'_>> {
        // SAFETY: The skb retains its socket or request. The helper excludes unpinned listeners.
        let raw = unsafe { bindings::skb_full_socket(self.skb.cast()) };
        Some(Socket {
            raw: NonNull::new(raw.cast())?,
            _scope: PhantomData,
        })
    }

    /// Snapshot of the CPU on which this hook runs. It does not pin the current CPU.
    pub fn cpu(&self) -> u32 {
        // SAFETY: The CPU number is sampled without accessing per-CPU storage.
        unsafe { bindings::network_cpu() }
    }

    /// Snapshot of the device currently attached to the skb, if present.
    pub fn device_name(&self) -> Option<InterfaceName> {
        // SAFETY: The packet's device, if any, is live during the hook.
        unsafe { interface_name(bindings::skb_device(self.skb.cast())) }
    }

    /// Borrows the attached conntrack entry and its classification for this skb.
    pub fn conntrack(&self) -> Option<Conntrack<'_>> {
        let mut info = 0;
        // SAFETY: The skb pins the conntrack entry and info is a writable out parameter.
        let raw = unsafe { bindings::skb_conntrack(self.skb.cast(), &mut info) };
        Some(Conntrack {
            raw: NonNull::new(raw)?,
            info: ConntrackInfo(info),
            _scope: PhantomData,
        })
    }
}

impl Socket<'_> {
    /// Cached owner UID of a full socket, optionally limited to stream and datagram sockets.
    /// This is `sk_uid`, distinct from the inode UID returned by `inode_uid`.
    pub fn owner_uid(&self, stream_or_dgram: bool) -> Option<u32> {
        let mut uid = 0;
        // SAFETY: This borrow retains the socket. The helper checks its kind before reading uid.
        unsafe { bindings::sock_owner(self.raw.as_ptr().cast(), stream_or_dgram, &mut uid) }
            .then_some(uid)
    }
}

/// Conntrack classification of the skb, including the direction bit encoded by netfilter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ConntrackInfo(pub u32);

impl ConntrackInfo {
    /// Established traffic in the original direction.
    pub const ESTABLISHED: Self = Self(0);
    /// New traffic in the original direction.
    pub const NEW: Self = Self(2);
    /// Established traffic in the reply direction.
    pub const ESTABLISHED_REPLY: Self = Self(3);
}

/// A conntrack entry retained by an skb for the duration of the hook.
pub struct Conntrack<'a> {
    raw: NonNull<c_void>,
    info: ConntrackInfo,
    _scope: PhantomData<&'a Packet<'a>>,
}

impl Conntrack<'_> {
    /// Returns the skb-specific classification.
    pub fn info(&self) -> ConntrackInfo {
        self.info
    }

    /// Reads the first Android conntrack OEM slot.
    ///
    /// # Safety
    /// The caller must own the OEM slot or share its owner's synchronization protocol.
    pub unsafe fn read_oem_data1(&self) -> u64 {
        // SAFETY: The skb retains the entry and the caller owns the slot protocol.
        unsafe { bindings::conntrack_oem_read(self.raw.as_ptr()) }
    }

    /// Writes the first Android conntrack OEM slot.
    ///
    /// # Safety
    /// The caller must own the OEM slot and preserve the slot owner's synchronization protocol.
    pub unsafe fn write_oem_data1(&self, value: u64) {
        // SAFETY: The skb retains the entry and the caller owns the slot protocol.
        unsafe { bindings::conntrack_oem_write(self.raw.as_ptr(), value) };
    }
}

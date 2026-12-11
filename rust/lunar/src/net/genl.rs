// SPDX-License-Identifier: GPL-2.0

//! Registered generic netlink families, parsed requests, and owned messages.

use crate::bindings;
use crate::ffi::c_void;
use core::ffi::CStr;
use core::{
    marker::PhantomData,
    mem::ManuallyDrop,
    ptr::NonNull,
    sync::atomic::{
        AtomicPtr,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*,
    types::Opaque, //
};

/// A multicast group of a generic netlink family.
#[repr(transparent)]
pub struct MulticastGroup(kernel::net::netlink::MulticastGroup);

impl MulticastGroup {
    /// Names a multicast group; the name is copied into the group.
    pub const fn const_new(name: &CStr) -> Self {
        Self(kernel::net::netlink::MulticastGroup::const_new(
            crate::str::as_kernel(name),
        ))
    }
}

/// Family-level policy for a single attribute index.
#[repr(transparent)]
pub struct Policy(bindings::nla_policy);

// SAFETY: All constructors make immutable integer-only policies, without pointer payloads.
unsafe impl Sync for Policy {}

impl Policy {
    /// Native 8-bit unsigned integer.
    pub const U8: Self = Self::new(bindings::NLA_U8, 0);
    /// Native-endian 16-bit unsigned integer.
    pub const U16: Self = Self::new(bindings::NLA_U16, 0);
    /// Native-endian 32-bit unsigned integer.
    pub const U32: Self = Self::new(bindings::NLA_U32, 0);
    /// Native-endian 64-bit unsigned integer.
    pub const U64: Self = Self::new(bindings::NLA_U64, 0);

    /// Legacy unspecified attribute with a minimum length, zero for no minimum.
    pub const fn unspecified(min_len: u16) -> Self {
        Self::new(bindings::NLA_UNSPEC, min_len)
    }

    /// Binary payload with a maximum length, zero for no maximum.
    pub const fn binary(max_len: u16) -> Self {
        Self::new(bindings::NLA_BINARY, max_len)
    }

    /// String payload with a maximum length, zero for no maximum.
    pub const fn string(max_len: u16) -> Self {
        Self::new(bindings::NLA_STRING, max_len)
    }

    const fn new(kind: u32, len: u16) -> Self {
        Self(bindings::nla_policy {
            type_: kind as u8,
            validation_type: 0,
            len,
            __bindgen_anon_1: bindings::nla_policy__bindgen_ty_1 {
                range: core::ptr::null(),
            },
        })
    }
}

/// Access control enforced by the generic netlink core.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Permission {
    /// No capability check at this operation.
    Any = 0,
    /// Require CAP_NET_ADMIN in the initial user namespace.
    Admin = bindings::GENL_ADMIN_PERM as u8,
    /// Require CAP_NET_ADMIN in the network namespace's owning user namespace.
    NamespaceAdmin = bindings::GENL_UNS_ADMIN_PERM as u8,
}

/// Attribute validation mode selected by the native generic netlink core.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Validation {
    /// Apply the strict policy.
    Strict = 0,
    /// Use liberal validation for a pre-existing protocol.
    Legacy = (bindings::genl_validate_flags_GENL_DONT_VALIDATE_STRICT
        | bindings::genl_validate_flags_GENL_DONT_VALIDATE_DUMP) as u8,
}

/// Context in which to allocate a message and deliver it to listeners.
#[derive(Clone, Copy)]
pub enum Allocation {
    /// Process context where allocations may sleep.
    Sleepable,
    /// Non-sleeping context, including a netfilter hook.
    Atomic,
}

impl Allocation {
    const fn flags(self) -> bindings::gfp_t {
        match self {
            Self::Sleepable => bindings::GFP_KERNEL,
            Self::Atomic => bindings::GFP_ATOMIC,
        }
    }
}

/// A synchronous generic netlink operation. The callback may sleep.
pub struct Command {
    id: u8,
    permission: Permission,
    validation: Validation,
    doit: fn(&Request<'_>) -> Result,
}

impl Command {
    /// Defines a command with explicit access and validation modes.
    pub const fn new(
        id: u8,
        permission: Permission,
        validation: Validation,
        doit: fn(&Request<'_>) -> Result,
    ) -> Self {
        Self {
            id,
            permission,
            validation,
            doit,
        }
    }

    /// Defines a legacy administrative command.
    pub const fn legacy_admin(id: u8, doit: fn(&Request<'_>) -> Result) -> Self {
        Self::new(id, Permission::Admin, Validation::Legacy, doit)
    }
}

/// The wire-visible definition of a family with no private header.
pub struct Config {
    /// Native family name, including its terminating NUL.
    pub name: &'static CStr,
    /// Protocol version in the generic netlink header.
    pub version: u8,
    /// One entry per attribute index, including index zero. Empty for no policy.
    pub policy: &'static [Policy],
    /// First command subject to reserved-field validation. Zero for new protocols.
    pub reserved_start: u8,
    /// Whether this family is visible outside the initial network namespace.
    pub all_namespaces: bool,
    /// Supported request commands.
    pub commands: &'static [Command],
    /// Multicast groups indexed relative to this family.
    pub groups: &'static [MulticastGroup],
}

/// A static family definition that publishes its live registration to notification producers.
pub struct Family {
    config: Config,
    live: AtomicPtr<bindings::genl_family>,
}

#[repr(C)]
struct Registered {
    raw: Opaque<bindings::genl_family>,
    family: &'static Family,
    _ops: KVec<bindings::genl_ops>,
}

/// Owns a live family. Drop waits for callbacks and concurrent multicast sends.
#[must_use]
pub struct Registration(KBox<Registered>);

// SAFETY: The allocation is pinned; only the core mutates the native registration.
unsafe impl Send for Registration {}

// SAFETY: A shared registration exposes no mutable state or unsynchronized operations.
unsafe impl Sync for Registration {}

impl Family {
    /// Defines an initially unregistered family.
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            live: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// Registers the family in process context. The kernel serializes all `doit` operations.
    ///
    /// # Safety
    /// The registration and any callback state must be drained before their module unloads.
    /// Do not forget the owner or drop it from its callback or a context that cannot sleep.
    pub unsafe fn register(&'static self, module: &ThisModule) -> Result<Registration> {
        let config = &self.config;
        let ops_len = u8::try_from(config.commands.len()).map_err(|_| EINVAL)?;
        let groups_len = u8::try_from(config.groups.len()).map_err(|_| EINVAL)?;
        let maxattr = u16::try_from(config.policy.len().saturating_sub(1)).map_err(|_| EINVAL)?;
        let mut ops = KVec::new();
        for command in config.commands {
            ops.push(
                bindings::genl_ops {
                    doit: Some(dispatch),
                    cmd: command.id,
                    flags: command.permission as u8,
                    validate: command.validation as u8,
                    ..Default::default()
                },
                GFP_KERNEL,
            )?;
        }
        let mut raw = bindings::genl_family {
            version: u32::from(config.version),
            maxattr: u32::from(maxattr),
            resv_start_op: config.reserved_start,
            module: module.as_ptr(),
            policy: if config.policy.is_empty() {
                core::ptr::null()
            } else {
                config.policy.as_ptr().cast()
            },
            ops: ops.as_ptr(),
            n_ops: ops_len,
            mcgrps: config.groups.as_ptr().cast(),
            n_mcgrps: groups_len,
            ..Default::default()
        };
        let name = config.name.to_bytes_with_nul();
        if name.len() <= 1 || name.len() > raw.name.len() {
            return Err(EINVAL);
        }
        for (slot, byte) in raw.name.iter_mut().zip(name) {
            *slot = *byte as _;
        }
        raw.set_netnsok(u8::from(config.all_namespaces));
        let owner = KBox::new(
            Registered {
                raw: Opaque::new(raw),
                family: self,
                _ops: ops,
            },
            GFP_KERNEL,
        )?;
        let raw = owner.raw.get();
        // SAFETY: The heap allocation pins raw and its table, and the static definition outlives it.
        to_result(unsafe { bindings::genl_register_family(raw) })?;
        self.live.store(raw, Ordering::Release);
        Ok(Registration(owner))
    }

    /// Sends to the given family-relative group in the initial network namespace.
    /// Use [`Allocation::Atomic`] in a hook or other non-sleeping context.
    pub fn multicast(
        &self,
        command: u8,
        group: u32,
        attrs: &[Attr<'_>],
        allocation: Allocation,
    ) -> Result {
        self.multicast_in(Namespace::initial(), command, group, 0, attrs, allocation)
    }

    /// Sends to a specific namespace, optionally excluding one recipient port ID.
    pub fn multicast_in(
        &self,
        net: Namespace<'_>,
        command: u8,
        group: u32,
        exclude: u32,
        attrs: &[Attr<'_>],
        allocation: Allocation,
    ) -> Result {
        if group as usize >= self.config.groups.len() {
            return Err(EINVAL);
        }
        if !self.config.all_namespaces && net.raw != Namespace::initial().raw {
            return Err(ENOENT);
        }
        // SAFETY: This SRCU domain permits readers from process and network hook context.
        let _read = ReadGuard(unsafe { bindings::netlink_read_lock() });
        let raw = NonNull::new(self.live.load(Ordering::Acquire)).ok_or(ENODEV)?;
        let skb = Skb::message(raw, 0, 0, command, attrs, allocation)?;
        // SAFETY: The live family is protected by SRCU, the namespace is borrowed, and the
        // checked group index ensures the native function consumes the skb on all paths.
        to_result(unsafe {
            bindings::genl_multicast(
                raw.as_ptr(),
                net.raw,
                skb.take(),
                exclude,
                group,
                allocation.flags(),
            )
        })
    }
}

struct ReadGuard(i32);

impl Drop for ReadGuard {
    fn drop(&mut self) {
        // SAFETY: This guard returns the SRCU index on the same execution context.
        unsafe { bindings::netlink_read_unlock(self.0) };
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.0
            .family
            .live
            .store(core::ptr::null_mut(), Ordering::Release);
        // SAFETY: This owner registered the family. SRCU drains producers that found it before
        // the unpublish, then the generic netlink core drains requests before we free the table.
        unsafe {
            bindings::netlink_drain();
            bindings::genl_unregister_family(self.0.raw.get());
        }
    }
}

/// A callback-scoped or initial network namespace.
#[derive(Clone, Copy)]
pub struct Namespace<'a> {
    raw: *mut bindings::net,
    _lifetime: PhantomData<&'a ()>,
}

impl Namespace<'static> {
    /// The initial network namespace.
    pub fn initial() -> Self {
        Self {
            raw: &raw mut bindings::init_net,
            _lifetime: PhantomData,
        }
    }
}

/// A received command and its kernel-parsed attributes.
pub struct Request<'a> {
    info: &'a bindings::genl_info,
    family: &'static Family,
    uid: u32,
}

impl Request<'_> {
    /// The command number received from the sender.
    pub fn command(&self) -> u8 {
        // SAFETY: The request header lives until the native callback returns.
        unsafe { (*self.info.genlhdr).cmd }
    }

    /// The sender's port ID, taken from the skb rather than the request header.
    pub fn port(&self) -> u32 {
        self.info.snd_portid
    }

    /// The sender's sequence number.
    pub fn sequence(&self) -> u32 {
        self.info.snd_seq
    }

    /// The authenticated sender UID in the initial user namespace.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// The sender's network namespace.
    pub fn namespace(&self) -> Namespace<'_> {
        // SAFETY: The request and its network namespace live throughout the native callback.
        let raw = unsafe { bindings::genl_net(core::ptr::from_ref(self.info).cast_mut()) };
        Namespace {
            raw,
            _lifetime: PhantomData,
        }
    }

    /// A validated attribute's payload without its header or alignment padding.
    pub fn attr(&self, index: u16) -> Option<&[u8]> {
        if index == 0
            || usize::from(index) >= self.family.config.policy.len()
            || self.info.attrs.is_null()
        {
            return None;
        }
        // SAFETY: The policy's size is also the size of the kernel's parsed attribute table.
        let attr = NonNull::new(unsafe { *self.info.attrs.add(usize::from(index)) })?;
        // SAFETY: The kernel parser validated the header and extent of the attribute in the skb.
        let len = usize::from(unsafe { attr.as_ref().nla_len }).checked_sub(size_of_nla())?;
        // SAFETY: The validated payload is initialized and borrowed only for this callback.
        Some(unsafe { core::slice::from_raw_parts(attr.as_ptr().add(1).cast(), len) })
    }

    /// Decodes a native-endian 32-bit integer, accepting legacy padding after the value.
    pub fn u32(&self, index: u16) -> Option<u32> {
        Some(u32::from_ne_bytes(
            self.attr(index)?.get(..4)?.try_into().ok()?,
        ))
    }

    /// Replies in the sender's namespace to the authenticated port, echoing the request sequence.
    pub fn reply(&self, command: u8, attrs: &[Attr<'_>]) -> Result {
        let raw = NonNull::new(self.info.family.cast_mut()).ok_or(ENODEV)?;
        let skb = Skb::message(
            raw,
            self.port(),
            self.sequence(),
            command,
            attrs,
            Allocation::Sleepable,
        )?;
        // SAFETY: The callback retains the namespace and unicast takes ownership of the skb.
        to_result(unsafe { bindings::genl_unicast(self.namespace().raw, skb.take(), self.port()) })
    }
}

/// A borrowed payload to encode as one attribute in an outgoing message.
pub struct Attr<'a> {
    /// Attribute index and any native type flags.
    pub id: u16,
    /// Payload bytes in wire order.
    pub data: &'a [u8],
}

struct Skb(NonNull<bindings::sk_buff>);

const fn size_of_nla() -> usize {
    core::mem::size_of::<bindings::nlattr>()
}

fn message_too_large() -> Error {
    Error::from_errno(-(bindings::EMSGSIZE as i32))
}

impl Skb {
    fn message(
        family: NonNull<bindings::genl_family>,
        port: u32,
        seq: u32,
        cmd: u8,
        attrs: &[Attr<'_>],
        allocation: Allocation,
    ) -> Result<Self> {
        let mut space = 0usize;
        for attr in attrs {
            let len = attr
                .data
                .len()
                .checked_add(size_of_nla())
                .ok_or_else(message_too_large)?;
            u16::try_from(len).map_err(|_| message_too_large())?;
            space = space
                .checked_add((len + 3) & !3)
                .ok_or_else(message_too_large)?;
        }
        if space > (i32::MAX - 64) as usize {
            return Err(message_too_large());
        }
        // SAFETY: The bounded allocation request includes all padded attribute lengths.
        let skb = unsafe { bindings::genl_alloc(space, allocation.flags()) };
        let skb = Self(NonNull::new(skb).ok_or(ENOMEM)?);
        let raw = skb.0.as_ptr();
        // SAFETY: skb is exclusively owned and the caller retains the native family.
        let header = unsafe { bindings::genlmsg_put(raw, port, seq, family.as_ptr(), 0, cmd) };
        if header.is_null() {
            return Err(message_too_large());
        }
        for attr in attrs {
            // SAFETY: The skb is exclusively owned and each checked payload is readable.
            to_result(unsafe {
                bindings::nla_put(
                    skb.0.as_ptr(),
                    i32::from(attr.id),
                    attr.data.len() as i32,
                    attr.data.as_ptr().cast::<c_void>(),
                )
            })?;
        }
        // SAFETY: This is the header returned for this skb, which is still exclusively owned.
        unsafe { bindings::genl_end(skb.0.as_ptr(), header) };
        Ok(skb)
    }

    fn take(self) -> *mut bindings::sk_buff {
        ManuallyDrop::new(self).0.as_ptr()
    }
}

impl Drop for Skb {
    fn drop(&mut self) {
        // SAFETY: The skb is still exclusively owned if it was not passed to the transport.
        unsafe { bindings::genl_free(self.0.as_ptr()) };
    }
}

/// # Safety
/// The generic netlink core retains the registered family, skb, and parsed info for the call.
unsafe extern "C" fn dispatch(skb: *mut bindings::sk_buff, info: *mut bindings::genl_info) -> i32 {
    // SAFETY: Only our operations call this function. raw is the first field of Registered.
    let (info, family, uid) = unsafe {
        let info = &*info;
        let owner = info.family.cast::<Registered>();
        (info, (*owner).family, bindings::netlink_uid(skb.cast()))
    };
    let request = Request { info, family, uid };
    let Some(command) = family
        .config
        .commands
        .iter()
        .find(|op| op.id == request.command())
    else {
        return -(bindings::EOPNOTSUPP as i32);
    };
    (command.doit)(&request).map_or_else(|error| error.to_errno(), |()| 0)
}

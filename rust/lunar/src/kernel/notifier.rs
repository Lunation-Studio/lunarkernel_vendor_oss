// SPDX-License-Identifier: GPL-2.0
//! Counted notifier registrations. Unregister drains callbacks before data is freed.
//! Process context only for registration/drop; do not drop while holding callback data locks.
use crate::bindings;

#[cfg(CONFIG_LUNAR_RUST_LUNAR_NETWORK)]
#[path = "notifier/netdev.rs"]
pub mod netdev;

use crate::ffi::c_void;
use crate::power_supply::Supply;
use core::ffi::CStr;
use core::ptr;
use kernel::prelude::*;
use kernel::types::Opaque;

/// A module-chain listener. Called under the module notifier's blocking read lock.
pub trait ModuleObserver: Send + Sync + 'static {
    /// A provider has become live; the callback may attempt late symbol resolution.
    fn live(&self);

    /// A provider has become live. The view is retained for the duration of the callback.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
    fn live_module(&self, _: &LiveModule) {
        self.live();
    }

    /// A provider is going away. Runs before module text is released; may drain readers.
    fn going(&self, _name: &CStr) {}
}

/// A module borrowed from a LIVE notification.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
pub struct LiveModule(*mut bindings::module);

#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
impl LiveModule {
    /// The notifying module's immutable name.
    pub fn name(&self) -> &CStr {
        // SAFETY: the module notifier retains the object. name is immutable and terminated.
        unsafe { CStr::from_ptr(core::ptr::addr_of!((*self.0).name).cast()) }
    }

    /// Samples a native unsigned-int parameter while holding the module parameter mutex.
    pub fn uint_parameter(&self, name: &CStr) -> Option<u32> {
        // SAFETY: the LIVE notification pins the module and its immutable parameter table.
        // The native uint ops identify exactly a suitably aligned u32 argument, and the
        // parameter lock serializes updates made through the parameter subsystem.
        unsafe {
            let module = self.0;
            for index in 0..(*module).num_kp as usize {
                let param = &*(*module).kp.add(index);
                if param.ops != core::ptr::addr_of!(bindings::param_ops_uint)
                    || CStr::from_ptr(param.name.cast()).to_bytes() != name.to_bytes()
                {
                    continue;
                }
                let arg = param.__bindgen_anon_1.arg.cast::<u32>();
                if arg.is_null() {
                    return None;
                }
                bindings::kernel_param_lock(module);
                let value = arg.read_volatile();
                bindings::kernel_param_unlock(module);
                return Some(value);
            }
        }
        None
    }

    /// Takes a permanent module reference for a provider that must stay loaded after boot.
    pub fn retain_permanently(&self) -> bool {
        // SAFETY: the module notifier holds the reference used for this acquisition attempt.
        unsafe { bindings::try_module_get(self.0) }
    }
}

/// A power-supply-chain listener, invoked by the subsystem's blocking notifier.
pub trait SupplyObserver: Send + Sync + 'static {
    /// Borrows the notifying supply only until this callback returns. Copy any worker inputs.
    fn event(&self, supply: Option<&Supply<'_>>) -> i32;
}

#[repr(C)]
struct Data<T> {
    nb: Opaque<bindings::notifier_block>,
    data: T,
}

/// Owns a module-chain registration and stable callback data.
pub struct ModuleNotifier<T: ModuleObserver>(KBox<Data<T>>);

// SAFETY: T is Send+Sync; notifier allocation is pinned and the chain serializes removal.
unsafe impl<T: ModuleObserver> Send for ModuleNotifier<T> {}

// SAFETY: the chain synchronizes callbacks and all callback state is Sync.
unsafe impl<T: ModuleObserver> Sync for ModuleNotifier<T> {}

impl<T: ModuleObserver> ModuleNotifier<T> {
    /// Registers a listener. The supplied data is retained until unregister finishes.
    pub fn new(data: T) -> Result<Self> {
        let item = KBox::new(
            Data {
                nb: Opaque::uninit(),
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: storage is exclusively unpublished; the C-compatible callback is monomorphized
        // for this exact allocation. No pointer is retained if registration fails.
        unsafe {
            ptr::write(
                item.nb.get(),
                bindings::notifier_block {
                    notifier_call: Some(module_event::<T>),
                    next: ptr::null_mut(),
                    priority: 0,
                },
            );
            kernel::error::to_result(bindings::register_module_notifier(item.nb.get()))?;
        }
        Ok(Self(item))
    }
}

impl<T: ModuleObserver> Drop for ModuleNotifier<T> {
    fn drop(&mut self) {
        // SAFETY: this object owns one registered notifier; blocking-chain removal drains readers.
        unsafe { bindings::unregister_module_notifier(self.0.nb.get()) };
    }
}

/// # Safety
/// nb belongs to the registered Data<T> and the chain retains it through this call.
unsafe extern "C" fn module_event<T: ModuleObserver>(
    nb: *mut bindings::notifier_block,
    event: crate::ffi::c_ulong,
    module: *mut c_void,
) -> i32 {
    // SAFETY: the notifier is the first repr(C) field and unregister waits for this callback.
    // C changes only nb, whose Opaque storage contains UnsafeCell; data is shared as Sync.
    let item = unsafe { &*nb.cast::<Data<T>>() };
    if event == bindings::module_state_MODULE_STATE_LIVE as _ {
        #[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
        if !module.is_null() {
            item.data.live_module(&LiveModule(module.cast()));
            return 1;
        }
        item.data.live();
    } else if event == bindings::module_state_MODULE_STATE_GOING as _ && !module.is_null() {
        // SAFETY: the module notifier retains the module for this call. Its terminated name
        // is immutable after loading, including during GOING, so this CStr cannot race a write.
        let name = unsafe {
            CStr::from_ptr(core::ptr::addr_of!((*module.cast::<bindings::module>()).name).cast())
        };
        item.data.going(name);
    }
    1
}

/// Owns a power-supply-chain registration and stable callback data.
pub struct SupplyNotifier<T: SupplyObserver>(KBox<Data<T>>);

// SAFETY: T is Send+Sync and the notifier allocation remains fixed through removal.
unsafe impl<T: SupplyObserver> Send for SupplyNotifier<T> {}

// SAFETY: all shared state is Sync and the chain handles concurrent callbacks.
unsafe impl<T: SupplyObserver> Sync for SupplyNotifier<T> {}

impl<T: SupplyObserver> SupplyNotifier<T> {
    /// Registers a listener; partial failure retains no registration.
    pub fn new(data: T) -> Result<Self> {
        let item = KBox::new(
            Data {
                nb: Opaque::uninit(),
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: initialize exclusively, then publish this pinned notifier to the matching chain.
        unsafe {
            ptr::write(
                item.nb.get(),
                bindings::notifier_block {
                    notifier_call: Some(supply_event::<T>),
                    next: ptr::null_mut(),
                    priority: 0,
                },
            );
            kernel::error::to_result(bindings::supply_notifier_register(item.nb.get()))?;
        }
        Ok(Self(item))
    }
}

impl<T: SupplyObserver> Drop for SupplyNotifier<T> {
    fn drop(&mut self) {
        // SAFETY: chain removal waits for callbacks before this allocation/data is freed.
        unsafe { bindings::supply_notifier_unregister(self.0.nb.get()) };
    }
}

/// # Safety
/// nb is our SupplyNotifier allocation; data is the chain's callback-local power_supply.
unsafe extern "C" fn supply_event<T: SupplyObserver>(
    nb: *mut bindings::notifier_block,
    _: crate::ffi::c_ulong,
    data: *mut c_void,
) -> i32 {
    // SAFETY: registration associates this callback with Data<T>, retained by chain removal.
    // C changes only the Opaque/UnsafeCell nb; the separately shared data is Sync.
    let item = unsafe { &*nb.cast::<Data<T>>() };
    // SAFETY: power_supply_changed_work invokes this blocking chain; provider unregister
    // waits for changed_work before releasing desc/driver data/code. This borrow ends here.
    let supply = unsafe { Supply::from_callback(data) };
    item.data.event(supply.as_ref())
}

/// The event that a reboot notifier receives (the `SYS_*` codes of `linux/reboot.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RebootEvent {
    /// `SYS_RESTART`: the system restarts.
    Restart,
    /// `SYS_HALT`: the system halts.
    Halt,
    /// `SYS_POWER_OFF`: the system powers off.
    PowerOff,
    /// Any other code.
    Other(crate::ffi::c_ulong),
}

impl RebootEvent {
    fn from_raw(event: crate::ffi::c_ulong) -> Self {
        match event {
            e if e == bindings::SYS_RESTART as crate::ffi::c_ulong => Self::Restart,
            e if e == bindings::SYS_HALT as crate::ffi::c_ulong => Self::Halt,
            e if e == bindings::SYS_POWER_OFF as crate::ffi::c_ulong => Self::PowerOff,
            e => Self::Other(e),
        }
    }
}

/// A reboot-chain listener.
///
/// Called in process context under the reboot chain's blocking read lock, before devices shut
/// down; it may sleep, but must not create or drop a [`RebootNotifier`] (see there). Use
/// [`log::panic`](crate::log::panic) for C's `panic()`: a Rust `panic!` is a kernel BUG.
pub trait RebootObserver: Send + Sync + 'static {
    /// The system restarts, halts or powers off.
    fn reboot(&self, event: RebootEvent);
}

/// Owns a reboot-chain registration (`register_reboot_notifier`, priority 0) and its data.
///
/// The callback returns `NOTIFY_DONE`. Dropping it unregisters and waits for running callbacks
/// before the data is freed. Register and drop in process context, never inside a reboot
/// callback: the callback runs with the chain's rwsem held for reading and registering or
/// unregistering takes it for writing, so creating one there, or dropping one (also through
/// state that the callback owns), deadlocks.
///
/// `Drop` is the only thing that unregisters. Do not `mem::forget` or otherwise leak one in a
/// module that can be unloaded or whose init can still fail: the chain then keeps a callback in
/// freed module code.
///
/// ```ignore
/// // C: register_reboot_notifier(&nb) with .notifier_call = on_reboot.
/// struct Panics;
/// impl RebootObserver for Panics {
///     fn reboot(&self, event: RebootEvent) {
///         if event == RebootEvent::Restart {
///             lunar::log::panic(c"restart\n");
///         }
///     }
/// }
/// let notifier = RebootNotifier::new(Panics)?;
/// ```
pub struct RebootNotifier<T: RebootObserver>(KBox<Data<T>>);

// SAFETY: T is Send+Sync; the notifier allocation is pinned and the chain serializes removal.
unsafe impl<T: RebootObserver> Send for RebootNotifier<T> {}

// SAFETY: the chain synchronizes callbacks and all callback state is Sync.
unsafe impl<T: RebootObserver> Sync for RebootNotifier<T> {}

impl<T: RebootObserver> RebootNotifier<T> {
    /// Registers a listener. The supplied data is retained until unregister finishes.
    pub fn new(data: T) -> Result<Self> {
        let item = KBox::new(
            Data {
                nb: Opaque::uninit(),
                data,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: storage is exclusively unpublished; the C-compatible callback is monomorphized
        // for this exact allocation. No pointer is retained if registration fails.
        unsafe {
            ptr::write(
                item.nb.get(),
                bindings::notifier_block {
                    notifier_call: Some(reboot_event::<T>),
                    next: ptr::null_mut(),
                    priority: 0,
                },
            );
            kernel::error::to_result(bindings::register_reboot_notifier(item.nb.get()))?;
        }
        Ok(Self(item))
    }
}

impl<T: RebootObserver> Drop for RebootNotifier<T> {
    fn drop(&mut self) {
        // SAFETY: this object owns one registered notifier; blocking-chain removal drains readers.
        unsafe { bindings::unregister_reboot_notifier(self.0.nb.get()) };
    }
}

/// # Safety
/// nb belongs to the registered Data<T> and the chain retains it through this call.
unsafe extern "C" fn reboot_event<T: RebootObserver>(
    nb: *mut bindings::notifier_block,
    event: crate::ffi::c_ulong,
    _: *mut c_void,
) -> i32 {
    // SAFETY: the notifier is the first repr(C) field and unregister waits for this callback.
    // C changes only nb, whose Opaque storage contains UnsafeCell; data is shared as Sync.
    let item = unsafe { &*nb.cast::<Data<T>>() };
    item.data.reboot(RebootEvent::from_raw(event));
    bindings::NOTIFY_DONE as i32
}

/// An atomic notifier chain (C `struct atomic_notifier_head`) that the object glue defines,
/// whose calls pass a `D`.
///
/// [`atomic_notifier_head!(name: D)`](crate::atomic_notifier_head) has the glue define the chain
/// with `ATOMIC_NOTIFIER_HEAD(name)` and declares this handle, a `static` of the same name, in
/// the Rust source. `D` is the type of the data that every call of the chain passes, from Rust
/// through [`call`](Self::call) and from the feature's C code, and that every listener receives.
/// Callbacks run under RCU in the caller's context, which may be atomic.
///
/// ```ignore
/// // C: ATOMIC_NOTIFIER_HEAD(demo_chain);
/// //    atomic_notifier_call_chain(&demo_chain, 0, &data);
/// //    atomic_notifier_chain_register(&demo_chain, &nb);
/// lunar::atomic_notifier_head!(demo_chain: DemoData);
///
/// demo_chain.call(0, &mut data)?;
/// let registration = demo_chain.register(Counter::new())?;
/// ```
pub struct AtomicHead<D> {
    head: *mut bindings::atomic_notifier_head,
    _data: core::marker::PhantomData<fn(&mut D)>,
}

// SAFETY: the chain's own spinlock serializes registration, and calls read it under RCU from
// any CPU; the handle is only the address of the permanent chain.
unsafe impl<D> Sync for AtomicHead<D> {}

impl<D: 'static> AtomicHead<D> {
    /// Use [`atomic_notifier_head!`](crate::atomic_notifier_head).
    ///
    /// # Safety
    /// `head` is an initialized chain (`ATOMIC_NOTIFIER_HEAD`) that is never freed, and every
    /// call of it passes the address of a valid `D` that nothing else uses during the call.
    #[doc(hidden)]
    pub const unsafe fn from_raw(head: *mut bindings::atomic_notifier_head) -> Self {
        Self {
            head,
            _data: core::marker::PhantomData,
        }
    }

    /// Calls every callback of the chain in priority order (C `atomic_notifier_call_chain()`).
    ///
    /// Works in any context; the callbacks run on this CPU under an RCU read lock and receive
    /// `val` and `data`, which they must not keep. Returns the error of the callback that
    /// stopped the chain (C `notifier_to_errno()`), if any.
    pub fn call(&self, val: crate::ffi::c_ulong, data: &mut D) -> Result {
        // SAFETY: the chain is permanent by the invariant of from_raw. data is exclusively
        // borrowed for this synchronous call; atomic chain callbacks do not keep it.
        let ret = unsafe {
            bindings::atomic_notifier_call_chain(self.head, val, ptr::from_mut(data).cast())
        };
        let ret = ret & !(bindings::NOTIFY_STOP_MASK as i32);
        if ret > bindings::NOTIFY_OK as i32 {
            return Err(Error::from_errno(bindings::NOTIFY_OK as i32 - ret));
        }
        Ok(())
    }

    /// Whether no callback is registered (C `atomic_notifier_call_chain_is_empty()`, which GKI
    /// does not export: the same `rcu_access_pointer()` test of the head, read once here).
    ///
    /// The answer may change at once; use it only to skip preparing the data of a call.
    pub fn is_empty(&self) -> bool {
        // SAFETY: the chain is permanent and its head pointer an aligned word that registration
        // changes under the chain lock; the read never dereferences it.
        unsafe {
            let head = core::ptr::addr_of!((*self.head).head);
            crate::sync::read_once::read_word::<0>(head.cast()) == 0
        }
    }

    /// Registers a listener (C `atomic_notifier_chain_register()`) and returns the owner of the
    /// registration, which unregisters it on drop.
    ///
    /// Call it in process context: it allocates the notifier block with `GFP_KERNEL`.
    pub fn register<T: AtomicObserver<D>>(
        &'static self,
        observer: T,
    ) -> Result<AtomicNotifier<T, D>> {
        let item = KBox::new(
            Data {
                nb: Opaque::uninit(),
                data: observer,
            },
            GFP_KERNEL,
        )?;
        // SAFETY: storage is exclusively unpublished; the C-compatible callback is monomorphized
        // for this exact allocation. No pointer is retained if registration fails.
        unsafe {
            ptr::write(
                item.nb.get(),
                bindings::notifier_block {
                    notifier_call: Some(atomic_event::<T, D>),
                    next: ptr::null_mut(),
                    priority: 0,
                },
            );
            kernel::error::to_result(bindings::atomic_notifier_chain_register(
                self.head,
                item.nb.get(),
            ))?;
        }
        Ok(AtomicNotifier { head: self, item })
    }

    /// Registers a notifier block that C owns (C `atomic_notifier_chain_register()`), for an
    /// exported registration function.
    ///
    /// # Safety
    /// `block` is a valid notifier block whose callback reads the data of a call as a `D` that
    /// it borrows exclusively until it returns, without keeping its address, and whose callback
    /// and storage stay live until [`unregister_raw`](Self::unregister_raw) has returned for it.
    pub unsafe fn register_raw(&self, block: *mut bindings::notifier_block) -> Result {
        // SAFETY: the chain is permanent; the caller keeps the block live while registered.
        kernel::error::to_result(unsafe {
            bindings::atomic_notifier_chain_register(self.head, block)
        })
    }

    /// Unregisters a C-owned notifier block (C `atomic_notifier_chain_unregister()`) and waits
    /// until no call still runs its callback.
    ///
    /// # Safety
    /// `block` was registered with [`register_raw`](Self::register_raw) or is not on the
    /// chain; the caller is in process context (this sleeps in `synchronize_rcu()`).
    pub unsafe fn unregister_raw(&self, block: *mut bindings::notifier_block) -> Result {
        // SAFETY: the chain is permanent; the caller may sleep and owns the block.
        kernel::error::to_result(unsafe {
            bindings::atomic_notifier_chain_unregister(self.head, block)
        })
    }
}

/// A listener on an atomic notifier chain whose calls pass a `D` ([`AtomicHead::register`]).
pub trait AtomicObserver<D>: Send + Sync + 'static {
    /// Handles one call of the chain with the caller's `val` and data.
    ///
    /// Runs on the calling CPU under an RCU read lock, possibly with IRQs disabled: it must not
    /// sleep, nor register or drop a notifier. The listeners of one call run one after the
    /// other and may change `data`. An error stops the chain and is what [`AtomicHead::call`]
    /// returns (C `notifier_from_errno()`).
    fn notify(&self, val: crate::ffi::c_ulong, data: &mut D) -> Result;
}

/// Owns an atomic-chain registration and its data; dropping it unregisters.
///
/// Drop it in process context and never inside a callback of the chain: unregistering waits for
/// running callbacks with `synchronize_rcu()`, which sleeps. `Drop` is the only thing that
/// unregisters: do not leak one in a module that can be unloaded.
pub struct AtomicNotifier<T: AtomicObserver<D>, D: 'static> {
    head: &'static AtomicHead<D>,
    item: KBox<Data<T>>,
}

// SAFETY: T is Send+Sync; the notifier allocation is pinned and the chain serializes removal.
unsafe impl<T: AtomicObserver<D>, D: 'static> Send for AtomicNotifier<T, D> {}

// SAFETY: the chain synchronizes callbacks and all callback state is Sync.
unsafe impl<T: AtomicObserver<D>, D: 'static> Sync for AtomicNotifier<T, D> {}

impl<T: AtomicObserver<D>, D: 'static> Drop for AtomicNotifier<T, D> {
    fn drop(&mut self) {
        // SAFETY: this object owns one registered block; unregistering waits for an RCU grace
        // period, so no callback uses the allocation once it returns.
        unsafe { bindings::atomic_notifier_chain_unregister(self.head.head, self.item.nb.get()) };
    }
}

/// # Safety
/// nb belongs to the registered Data<T> and the chain retains it through this call; data is
/// the address of a valid D used by nothing else during the call (AtomicHead::from_raw).
unsafe extern "C" fn atomic_event<T: AtomicObserver<D>, D>(
    nb: *mut bindings::notifier_block,
    val: crate::ffi::c_ulong,
    data: *mut c_void,
) -> i32 {
    // SAFETY: the notifier is the first repr(C) field and unregister waits for this callback.
    // C changes only nb, whose Opaque storage contains UnsafeCell; data is shared as Sync.
    let item = unsafe { &*nb.cast::<Data<T>>() };
    // SAFETY: every call of the chain passes an exclusive valid D, by the invariant of the
    // head, and the listeners run one at a time.
    let data = unsafe { &mut *data.cast::<D>() };
    match item.data.notify(val, data) {
        Ok(()) => bindings::NOTIFY_OK as i32,
        Err(error) => {
            bindings::NOTIFY_STOP_MASK as i32 | (bindings::NOTIFY_OK as i32 - error.to_errno())
        }
    }
}

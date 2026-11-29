// SPDX-License-Identifier: GPL-2.0
//! Counted notifier registrations. Unregister drains callbacks before data is freed.
//! Process context only for registration/drop; do not drop while holding callback data locks.
use crate::bindings;

#[cfg(CONFIG_LUNAR_RUST_NETWORK)]
#[path = "notifier/netdev.rs"]
pub mod netdev;

use crate::ffi::c_void;
use crate::power_supply::Supply;
use core::ptr;
use kernel::prelude::*;
use kernel::types::Opaque;

/// A module-chain listener. Called under the module notifier's blocking read lock.
pub trait ModuleObserver: Send + Sync + 'static {
    /// A provider has become live; the callback may attempt late symbol resolution.
    fn live(&self);

    /// A provider has become live. The view is retained for the duration of the callback.
    #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
    fn live_module(&self, _: &LiveModule) {
        self.live();
    }

    /// A provider is going away. Runs before module text is released; may drain readers.
    fn going(&self, _name: &CStr) {}
}

/// A module borrowed from a LIVE notification.
#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
pub struct LiveModule(*mut bindings::module);

#[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
impl LiveModule {
    /// The notifying module's immutable name.
    pub fn name(&self) -> &CStr {
        // SAFETY: the module notifier retains the object. name is immutable and terminated.
        unsafe { CStr::from_char_ptr(core::ptr::addr_of!((*self.0).name).cast()) }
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
                    || CStr::from_char_ptr(param.name).as_bytes() != name.as_bytes()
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
        #[cfg(CONFIG_LUNAR_RUST_DEVICE_IO)]
        if !module.is_null() {
            item.data.live_module(&LiveModule(module.cast()));
            return 1;
        }
        item.data.live();
    } else if event == bindings::module_state_MODULE_STATE_GOING as _ && !module.is_null() {
        // SAFETY: the module notifier retains the module for this call. Its terminated name
        // is immutable after loading, including during GOING, so this CStr cannot race a write.
        let name = unsafe {
            CStr::from_char_ptr(
                core::ptr::addr_of!((*module.cast::<bindings::module>()).name).cast(),
            )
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
///             lunar::log::panic(c_str!("restart\n"));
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

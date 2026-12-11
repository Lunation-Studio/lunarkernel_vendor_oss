// SPDX-License-Identifier: GPL-2.0
// Ported from ACK android17-6.18-2026-06_r75 (ca332eba048a) rust/kernel/driver.rs.
// Changes: crate paths (PinInit from the lunar prelude); no ACPI (acpi_id_table()/acpi_id_info()
// removed, id_info() only looks at the OF table); Registration::register() allocates the
// registration (lunar's own); ProbeError is re-exported from lunar's probe.rs; module_driver! is a
// macro_rules! that on 6.12 builds a kernel::Module (6.12 has no InPlaceModule) holding a
// Pin<KBox<Registration<_>>> and maps the 6.18 `authors: [..]` key to the single `author:` key of
// 6.12's module!, and on 6.18 builds r75's InPlaceModule; doc examples are not built.

//! Generic support for drivers of different buses (e.g., PCI, Platform, Amba, etc.).
//!
//! This documentation describes how to implement a bus specific driver API and how to align it with
//! the design of (bus specific) devices.
//!
//! Note: Readers are expected to know the content of the documentation of [`Device`] and
//! [`DeviceContext`].
//!
//! # Driver Trait
//!
//! The main driver interface is defined by a bus specific driver trait. For instance:
//!
//! ```ignore
//! pub trait Driver: Send {
//!     /// The type holding information about each device ID supported by the driver.
//!     type IdInfo: 'static;
//!
//!     /// The table of OF device ids supported by the driver.
//!     const OF_ID_TABLE: Option<of::IdTable<Self::IdInfo>> = None;
//!
//!     /// Driver probe.
//!     fn probe(dev: &Device<device::Core>, id_info: &Self::IdInfo) -> Result<Pin<KBox<Self>>>;
//!
//!     /// Driver unbind (optional).
//!     fn unbind(dev: &Device<device::Core>, this: Pin<&Self>) {
//!         let _ = (dev, this);
//!     }
//! }
//! ```
//!
//! For specific examples see:
//!
//! * [`platform::Driver`](crate::platform::Driver)
//!
//! The `probe()` callback should return a `Result<Pin<KBox<Self>>>`, i.e. the driver's private
//! data. The bus abstraction should store the pointer in the corresponding bus device. The generic
//! [`Device`] infrastructure provides common helpers for this purpose on its
//! [`Device<CoreInternal>`] implementation.
//!
//! All driver callbacks should provide a reference to the driver's private data. Once the driver
//! is unbound from the device, the bus abstraction should take back the ownership of the driver's
//! private data from the corresponding [`Device`] and [`drop`] it.
//!
//! All driver callbacks should provide a [`Device<Core>`] reference (see also [`device::Core`]).
//!
//! # Adapter
//!
//! The adapter implementation of a bus represents the abstraction layer between the C bus
//! callbacks and the Rust bus callbacks. It therefore has to be generic over an implementation of
//! the [driver trait](#driver-trait).
//!
//! ```ignore
//! pub struct Adapter<T: Driver>;
//! ```
//!
//! There's a common [`Adapter`] trait that can be implemented to inherit common driver
//! infrastructure, such as finding the ID info from an [`of::IdTable`].
//!
//! # Driver Registration
//!
//! In order to register C driver types (such as `struct platform_driver`) the [adapter](#adapter)
//! should implement the [`RegistrationOps`] trait.
//!
//! This trait implementation can be used to create the actual registration with the common
//! [`Registration`] type.
//!
//! Typically, bus abstractions want to provide a bus specific `module_bus_driver!` macro, which
//! creates a kernel module with exactly one [`Registration`] for the bus specific adapter.
//!
//! The generic driver infrastructure provides a helper for this with the [`module_driver`] macro.
//!
//! # Device IDs
//!
//! Besides the common device ID types, such as [`of::DeviceId`], most buses
//! may need to implement their own device ID types.
//!
//! For this purpose the generic infrastructure in [`device_id`] should be used.
//!
//! [`Core`]: device::Core
//! [`Device`]: device::Device
//! [`Device<Core>`]: device::Device<device::Core>
//! [`Device<CoreInternal>`]: device::Device<device::CoreInternal>
//! [`DeviceContext`]: device::DeviceContext
//! [`device_id`]: crate::device_id
//! [`module_driver`]: crate::module_driver

use crate::prelude::{
    InPlaceInit,
    KBox,
    PinInit,
    GFP_KERNEL, //
};
use crate::str::CStr;
use crate::{
    device,
    of, //
};
use core::pin::Pin;
use kernel::error::{
    Error,
    Result, //
};
use kernel::prelude::{
    pin_data,
    pinned_drop, //
};
use kernel::{
    try_pin_init,
    types::Opaque,
    ThisModule, //
};

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
pub use crate::probe::ProbeError;

/// The [`RegistrationOps`] trait serves as generic interface for subsystems (e.g., PCI, Platform,
/// Amba, etc.) to provide the corresponding subsystem specific implementation to register /
/// unregister a driver of the particular type (`RegType`).
///
/// For instance, the PCI subsystem would set `RegType` to `bindings::pci_driver` and call
/// `bindings::__pci_register_driver` from `RegistrationOps::register` and
/// `bindings::pci_unregister_driver` from `RegistrationOps::unregister`.
///
/// # Safety
///
/// A call to [`RegistrationOps::unregister`] for a given instance of `RegType` is only valid if a
/// preceding call to [`RegistrationOps::register`] has been successful.
pub unsafe trait RegistrationOps {
    /// The type that holds information about the registration. This is typically a struct defined
    /// by the C portion of the kernel.
    type RegType: Default;

    /// Registers a driver.
    ///
    /// # Safety
    ///
    /// On success, `reg` must remain pinned and valid until the matching call to
    /// [`RegistrationOps::unregister`].
    unsafe fn register(
        reg: &Opaque<Self::RegType>,
        name: &'static CStr,
        module: &'static ThisModule,
    ) -> Result;

    /// Unregisters a driver previously registered with [`RegistrationOps::register`].
    ///
    /// # Safety
    ///
    /// Must only be called after a preceding successful call to [`RegistrationOps::register`] for
    /// the same `reg`.
    unsafe fn unregister(reg: &Opaque<Self::RegType>);
}

/// A [`Registration`] is a generic type that represents the registration of some driver type (e.g.
/// `bindings::pci_driver`). Therefore a [`Registration`] must be initialized with a type that
/// implements the [`RegistrationOps`] trait, such that the generic `T::register` and
/// `T::unregister` calls result in the subsystem specific registration calls.
///
///Once the `Registration` structure is dropped, the driver is unregistered.
#[pin_data(PinnedDrop)]
pub struct Registration<T: RegistrationOps> {
    #[pin]
    reg: Opaque<T::RegType>,
}

// SAFETY: `Registration` has no fields or methods accessible via `&Registration`, so it is safe to
// share references to it with multiple threads as nothing can be done.
unsafe impl<T: RegistrationOps> Sync for Registration<T> {}

// SAFETY: Both registration and unregistration are implemented in C and safe to be performed from
// any thread, so `Registration` is `Send`.
unsafe impl<T: RegistrationOps> Send for Registration<T> {}

impl<T: RegistrationOps> Registration<T> {
    /// Allocates and registers a driver, as with `kzalloc(GFP_KERNEL)` and `driver_register()`.
    pub fn register(name: &'static CStr, module: &'static ThisModule) -> Result<Pin<KBox<Self>>> {
        KBox::pin_init(Self::new(name, module), GFP_KERNEL)
    }

    /// Creates a new instance of the registration object.
    pub fn new(name: &'static CStr, module: &'static ThisModule) -> impl PinInit<Self, Error> {
        try_pin_init!(Self {
            reg <- Opaque::try_ffi_init(|ptr: *mut T::RegType| {
                // SAFETY: `try_ffi_init` guarantees that `ptr` is valid for write.
                unsafe { ptr.write(T::RegType::default()) };

                // SAFETY: `try_ffi_init` guarantees that `ptr` is valid for write, and it has
                // just been initialised above, so it's also valid for read.
                let drv = unsafe { &*(ptr as *const Opaque<T::RegType>) };

                // SAFETY: `drv` is guaranteed to be pinned until `T::unregister`.
                unsafe { T::register(drv, name, module) }
            }),
        })
    }
}

#[pinned_drop]
impl<T: RegistrationOps> PinnedDrop for Registration<T> {
    fn drop(self: Pin<&mut Self>) {
        // SAFETY: The existence of `self` guarantees that `self.reg` has previously been
        // successfully registered with `T::register`
        unsafe { T::unregister(&self.reg) };
    }
}

/// Declares a kernel module that exposes a single driver.
///
/// It is meant to be used as a helper by other subsystems so they can more easily expose their own
/// macros.
///
/// The keys are those of 6.18: `type`, `name`, `authors` (or 6.12's `author`), `description`,
/// `license`, `alias` and `firmware`, in this order. 6.12's `module!` takes a single author, so
/// only the first entry of `authors` is recorded.
#[macro_export]
macro_rules! module_driver {
    (<$gen_type:ident>, $driver_ops:ty, { $($f:tt)* }) => {
        $crate::branch! {
            android16_6_12 => {
                $crate::module_driver!(@boxed <$gen_type>, $driver_ops, { $($f)* });
            }
            android17_6_18 => {
                $crate::module_driver!(@in_place <$gen_type>, $driver_ops, { $($f)* });
            }
        }
    };
    // 6.12: a `kernel::Module` (6.12 has no `InPlaceModule`) that holds the registration in a box.
    (@boxed <$gen_type:ident>, $driver_ops:ty, {
        type: $type:ty,
        name: $name:tt,
        authors: [$author:tt $(, $more_authors:tt)* $(,)?],
        $($f:tt)*
    }) => {
        $crate::module_driver!(@module <$gen_type>, $driver_ops, $type, $name, {
            author: $author,
            $($f)*
        });
    };
    (@boxed <$gen_type:ident>, $driver_ops:ty, {
        type: $type:ty,
        name: $name:tt,
        $($f:tt)*
    }) => {
        $crate::module_driver!(@module <$gen_type>, $driver_ops, $type, $name, { $($f)* });
    };
    // `name` and `author` stay `tt`: 6.12's `module!` only accepts plain string literals, not the
    // invisible groups that `literal` fragments become.
    (@module <$gen_type:ident>, $driver_ops:ty, $type:ty, $name:tt, { $($f:tt)* }) => {
        type Ops<$gen_type> = $driver_ops;

        struct DriverModule {
            _driver: ::core::pin::Pin<
                ::kernel::alloc::KBox<$crate::driver::Registration<Ops<$type>>>,
            >,
        }

        impl ::kernel::Module for DriverModule {
            fn init(
                module: &'static ::kernel::ThisModule,
            ) -> ::kernel::error::Result<Self> {
                Ok(Self {
                    _driver: $crate::driver::Registration::register($crate::__c_str!($name), module)?,
                })
            }
        }

        ::kernel::prelude::module! {
            type: DriverModule,
            name: $name,
            $($f)*
        }

        /// The log prefix of lunar's printing macros: the module name.
        #[doc(hidden)]
        const __PR_PREFIX: ::core::option::Option<&'static ::core::ffi::CStr> =
            $crate::log::__module_prefix(__LOG_PREFIX);
    };
    // 6.18: as r75, an `InPlaceModule` that holds the registration in place; 6.18's `module!`
    // takes the keys as they are.
    (@in_place <$gen_type:ident>, $driver_ops:ty, {
        type: $type:ty,
        name: $name:tt,
        $($f:tt)*
    }) => {
        type Ops<$gen_type> = $driver_ops;

        #[$crate::prelude::pin_data]
        struct DriverModule {
            #[pin]
            _driver: $crate::driver::Registration<Ops<$type>>,
        }

        impl ::kernel::InPlaceModule for DriverModule {
            fn init(
                module: &'static ::kernel::ThisModule,
            ) -> impl $crate::prelude::PinInit<Self, ::kernel::error::Error> {
                $crate::prelude::try_pin_init!(Self {
                    _driver <- $crate::driver::Registration::new($crate::__c_str!($name), module),
                })
            }
        }

        ::kernel::prelude::module! {
            type: DriverModule,
            name: $name,
            $($f)*
        }

        /// The log prefix of lunar's printing macros: the module name.
        #[doc(hidden)]
        const __PR_PREFIX: ::core::option::Option<&'static ::core::ffi::CStr> =
            $crate::log::__module_prefix(__LOG_PREFIX);
    };
}

/// The bus independent adapter to match a drivers and a devices.
///
/// This trait should be implemented by the bus specific adapter, which represents the connection
/// of a device and a driver.
///
/// It provides bus independent functions for device / driver interactions.
pub trait Adapter {
    /// The type holding driver private data about each device id supported by the driver.
    type IdInfo: 'static;

    /// The [`of::IdTable`] of the corresponding driver.
    fn of_id_table() -> Option<of::IdTable<Self::IdInfo>>;

    /// Returns the driver's private data from the matching entry in the [`of::IdTable`], if any.
    ///
    /// If this returns `None`, it means there is no match with an entry in the [`of::IdTable`].
    fn of_id_info(dev: &device::Device) -> Option<&'static Self::IdInfo> {
        #[cfg(not(CONFIG_OF))]
        {
            let _ = dev;
            None
        }

        #[cfg(CONFIG_OF)]
        {
            let table = Self::of_id_table()?;

            // SAFETY:
            // - `table` has static lifetime, hence it's valid for read,
            // - `dev` is guaranteed to be valid while it's alive, and so is `dev.as_raw()`.
            let raw_id = unsafe { crate::bindings::of_match_device(table.as_ptr(), dev.as_raw()) };

            if raw_id.is_null() {
                None
            } else {
                // SAFETY: `DeviceId` is a `#[repr(transparent)]` wrapper of `struct of_device_id`
                // and does not add additional invariants, so it's safe to transmute.
                let id = unsafe { &*raw_id.cast::<of::DeviceId>() };

                Some(
                    table.info(<of::DeviceId as crate::device_id::RawDeviceIdIndex>::index(
                        id,
                    )),
                )
            }
        }
    }

    /// Returns the driver's private data from the matching entry of any of the ID tables, if any.
    ///
    /// If this returns `None`, it means that there is no match in any of the ID tables directly
    /// associated with a [`device::Device`].
    fn id_info(dev: &device::Device) -> Option<&'static Self::IdInfo> {
        let id = Self::of_id_info(dev);
        if id.is_some() {
            return id;
        }

        None
    }
}

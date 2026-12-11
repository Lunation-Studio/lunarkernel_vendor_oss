// SPDX-License-Identifier: GPL-2.0

//! Exclusive GPIO descriptors with explicit direction and sleep capability.

use crate::{
    bindings,
    compat::device_raw,
    device::{
        Bound,
        Device, //
    },
    of::DeviceNode,
    prelude::*, //
};
use core::{
    marker::PhantomData,
    ptr::NonNull, //
};
use kernel::{
    error::to_result,
    sync::Arc,
    types::ForeignOwnable, //
};

/// The direction has not been asserted by this owner.
pub struct AsIs;

/// A line that has been configured as an input.
pub struct Input;

/// A line that has been configured as an output.
pub struct Output;

/// The GPIO controller may sleep when accessing this descriptor.
pub struct CanSleep;

/// The controller has confirmed that raw I/O is safe in atomic context.
pub struct Atomic;

pub(crate) struct Requested(NonNull<bindings::gpio_desc>);

// SAFETY: the GPIO consumer reference is not task-local.
unsafe impl Send for Requested {}

// SAFETY: raw reads are supported concurrently. Direction changes and writes require the
// unique Line owner, and the IRQ's retained reference cannot change either.
unsafe impl Sync for Requested {}

impl Drop for Requested {
    fn drop(&mut self) {
        // SAFETY: this is the last owner of the requested descriptor.
        unsafe { bindings::gpiod_put(self.0.as_ptr()) };
    }
}

/// A requested descriptor. Direction changes and release may sleep.
pub struct Line<D = AsIs, S = CanSleep> {
    requested: Arc<Requested>,
    _kind: PhantomData<(D, S)>,
}

impl Line {
    /// Requests an exact OF property by name and index. Returns the legacy global number as
    /// metadata for consumers with a numeric userspace ABI. I/O uses the descriptor exclusively.
    pub fn request_named(
        node: &DeviceNode<'_>,
        property: &CStr,
        index: i32,
    ) -> Result<(Self, u32)> {
        let number = Self::named_number_inner(node, property, index)?;
        Ok((Self::request_inner(number, property)?, number))
    }

    /// Looks up the numeric GPIO without taking ownership.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn named_number(node: &DeviceNode<'_>, property: &CStr, index: i32) -> Result<u32> {
        Self::named_number_inner(node, property, index)
    }

    /// Requests a numeric GPIO with an explicit consumer name.
    #[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
    pub fn request_number(number: u32, label: &CStr) -> Result<Self> {
        Self::request_inner(number, label)
    }

    fn named_number_inner(node: &DeviceNode<'_>, property: &CStr, index: i32) -> Result<u32> {
        let number =
            // SAFETY: the OF node and terminated property name are live for the lookup.
            unsafe { bindings::of_get_named_gpio(node.as_ptr(), property.as_ptr().cast(), index) };
        to_result(number)?;
        Ok(number as u32)
    }

    fn request_inner(number: u32, label: &CStr) -> Result<Self> {
        // SAFETY: GPIO core validates the number and copies the consumer label.
        to_result(unsafe { bindings::gpio_request(number, label.as_ptr().cast()) })?;
        // SAFETY: our successful request keeps the descriptor allocation live.
        let desc = unsafe { bindings::gpio_to_desc(number) };
        let Some(desc) = NonNull::new(desc) else {
            // SAFETY: undo the request on the number we just acquired.
            unsafe { bindings::gpio_free(number) };
            return Err(ENODEV);
        };
        let requested = Arc::new(Requested(desc), GFP_KERNEL)?;
        Ok(Self {
            requested,
            _kind: PhantomData,
        })
    }

    /// Requests an exact OF property and adds a device-managed reference to the descriptor.
    /// This lets a driver keep the line requested until the bus releases its devres stack.
    pub fn request_named_managed(
        dev: &Device<Bound>,
        node: &DeviceNode<'_>,
        property: &CStr,
        index: i32,
    ) -> Result<(Self, u32)> {
        let (line, number) = Self::request_named(node, property, index)?;
        let reference = line.requested.clone().into_foreign();
        // SAFETY: dev is bound, and the action owns one counted descriptor reference until
        // detach. On failure we take back that same reference below.
        let ret = unsafe {
            bindings::__devm_add_action(
                device_raw(dev),
                Some(release_managed),
                reference,
                c"lunar_gpio_release".as_ptr().cast(),
            )
        };
        if let Err(error) = to_result(ret) {
            // SAFETY: registration failed, so the devres action does not own the reference.
            drop(unsafe { Arc::<Requested>::from_foreign(reference) });
            return Err(error);
        }
        Ok((line, number))
    }

    /// Asserts input direction. Only typed inputs can be converted to GPIO IRQs.
    pub fn into_input(self) -> Result<Line<Input>> {
        // SAFETY: the descriptor is requested and its direction is exclusively owned.
        to_result(unsafe { bindings::gpiod_direction_input(self.raw()) })?;
        Ok(Line {
            requested: self.requested,
            _kind: PhantomData,
        })
    }

    /// Asserts raw output direction and returns a typed output.
    pub fn into_output(mut self, value: i32) -> Result<Line<Output>> {
        self.configure_output_raw(value)?;
        Ok(Line {
            requested: self.requested,
            _kind: PhantomData,
        })
    }

    /// Reasserts raw output direction on a legacy bidirectional interface.
    pub fn configure_output_raw(&mut self, value: i32) -> Result {
        // SAFETY: the descriptor is requested and its direction is exclusively owned.
        to_result(unsafe { bindings::gpiod_direction_output_raw(self.raw(), value) })
    }
}

unsafe extern "C" fn release_managed(data: *mut crate::ffi::c_void) {
    // SAFETY: the installed devres action owns exactly this Arc reference.
    drop(unsafe { Arc::<Requested>::from_foreign(data) });
}

impl<D, S> Line<D, S> {
    fn raw(&self) -> *mut bindings::gpio_desc {
        self.requested.0.as_ptr()
    }

    /// Reads the electrical level without interpreting the OF active-low flag. May sleep.
    pub fn get_raw_cansleep(&self) -> Result<i32> {
        // SAFETY: the descriptor is requested; the accessor accepts both controller kinds.
        let value = unsafe { bindings::gpiod_get_raw_value_cansleep(self.raw()) };
        to_result(value)?;
        Ok(value)
    }
}

impl<D> Line<D> {
    /// Checks the controller's sleep capability before admitting non-sleeping raw I/O.
    pub fn try_into_atomic(self) -> core::result::Result<Line<D, Atomic>, Self> {
        // SAFETY: the requested descriptor keeps the controller reference live.
        if unsafe { bindings::gpiod_cansleep(self.raw()) } != 0 {
            return Err(self);
        }
        Ok(Line {
            requested: self.requested,
            _kind: PhantomData,
        })
    }
}

impl<D> Line<D, Atomic> {
    /// Reads the electrical level without sleeping.
    pub fn get_raw(&self) -> Result<i32> {
        // SAFETY: construction checked that this descriptor is safe in atomic context.
        let value = unsafe { bindings::gpiod_get_raw_value(self.raw()) };
        to_result(value)?;
        Ok(value)
    }
}

impl<S> Line<Output, S> {
    /// Sets the electrical level. May sleep.
    pub fn set_raw_cansleep(&mut self, value: i32) -> Result {
        // SAFETY: this is the exclusive line owner, already configured as output.
        to_result(unsafe { bindings::gpiod_set_raw_value_cansleep(self.raw(), value) })
    }
}

impl Line<Output, Atomic> {
    /// Sets the electrical level without sleeping.
    pub fn set_raw(&mut self, value: i32) -> Result {
        // SAFETY: this is the exclusive output owner and the controller does not sleep.
        to_result(unsafe { bindings::gpiod_set_raw_value(self.raw(), value) })
    }
}

impl<S> Line<Input, S> {
    /// Resolves the IRQ and retains the request for as long as the IRQ is in use.
    pub fn irq(&self) -> Result<GpioIrq> {
        // SAFETY: a live requested input descriptor is valid for IRQ mapping.
        let irq = unsafe { bindings::gpiod_to_irq(self.raw()) };
        to_result(irq)?;
        Ok(GpioIrq {
            number: irq as u32,
            _line: self.requested.clone(),
        })
    }
}

/// An IRQ mapping that retains its input line.
pub struct GpioIrq {
    pub(crate) number: u32,
    _line: Arc<Requested>,
}

#[cfg(CONFIG_LUNAR_RUST_LUNAR_BUS_IO)]
impl GpioIrq {
    /// The mapped native number for diagnostics.
    pub fn number(&self) -> u32 {
        self.number
    }
}

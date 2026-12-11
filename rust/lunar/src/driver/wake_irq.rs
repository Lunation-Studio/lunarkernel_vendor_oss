// SPDX-License-Identifier: GPL-2.0

//! NULL-primary GPIO IRQ registrations and device wakeup guards.

use crate::ffi::c_void;
use crate::{
    bindings,
    compat::device_raw,
    device::{
        Bound,
        Device, //
    },
    gpio::GpioIrq,
    irq::IrqReturn,
    prelude::*, //
};
use core::sync::atomic::{
    AtomicBool,
    Ordering, //
};
use kernel::{
    error::to_result,
    sync::{
        aref::ARef,
        Arc,
        UniqueArc, //
    }, //
};

struct Source {
    dev: ARef<Device>,
    cleanup: bool,
    held: AtomicBool,
}

impl Drop for Source {
    fn drop(&mut self) {
        if !self.cleanup {
            return;
        }
        let dev = device_raw(&*self.dev);
        // SAFETY: the last owner has released its IRQ attachment and any active hold. The
        // counted device remains valid. This is device_init_wakeup(dev, false) on ACK.
        unsafe {
            bindings::device_wakeup_disable(dev);
            bindings::device_set_wakeup_capable(dev, false);
        }
    }
}

/// A wakeup-capable device. IRQ attachments and active holds retain it until they are cleared.
pub struct Wakeup(Arc<Source>);

impl Wakeup {
    /// Enables device wakeup. A partially successful setup is undone on error.
    pub fn new(dev: &Device<Bound>) -> Result<Self> {
        let (source, status) = Self::initialize(dev)?;
        status?;
        Ok(source)
    }

    /// Initializes wakeup and reports the native status separately. Consumers with a legacy
    /// best-effort wakeup policy may retain the owner even if wakeup-source allocation fails.
    pub fn initialize(dev: &Device<Bound>) -> Result<(Self, Result)> {
        let mut source = UniqueArc::new(
            Source {
                dev: dev.into(),
                cleanup: false,
                held: AtomicBool::new(false),
            },
            GFP_KERNEL,
        )?;
        let raw = device_raw(dev);
        // SAFETY: the bus has bound this device, and the source owns rollback. This is
        // device_init_wakeup(dev, true) on ACK.
        let status = unsafe {
            bindings::device_set_wakeup_capable(raw, true);
            bindings::device_wakeup_enable(raw)
        };
        source.cleanup = status != EEXIST.to_errno();
        Ok((Self(source.into()), to_result(status)))
    }

    /// Acquires a hold if none is active. Dropping the hold balances pm_stay_awake.
    pub fn stay_awake(&self) -> Option<Awake> {
        if !self.0.cleanup {
            return None;
        }
        self.0
            .held
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        // SAFETY: the source retains a valid wakeup device for the whole hold.
        unsafe { bindings::pm_stay_awake(device_raw(&*self.0.dev)) };
        Some(Awake(self.0.clone()))
    }
}

/// One active device wakeup hold.
pub struct Awake(Arc<Source>);

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: only the owner of this hold can relax it, and the device remains live.
        unsafe { bindings::pm_relax(device_raw(&*self.0.dev)) };
        self.0.held.store(false, Ordering::Release);
    }
}

/// Selects trigger and sharing flags for a threaded registration. ONESHOT is always applied.
#[derive(Clone, Copy)]
pub struct Flags(u32);

impl Flags {
    /// Keep the IRQ controller's existing trigger type.
    pub const NONE: Self = Self(0);
    /// Trigger on a rising edge.
    pub const RISING: Self = Self(bindings::IRQF_TRIGGER_RISING);
    /// Trigger on a falling edge.
    pub const FALLING: Self = Self(bindings::IRQF_TRIGGER_FALLING);
    /// Allow compatible handlers to share the IRQ.
    pub const SHARED: Self = Self(bindings::IRQF_SHARED);
}

impl core::ops::BitOr for Flags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// A threaded handler runs in process context and can use sleeping GPIO accessors.
pub trait Handler: Send + Sync + 'static {
    /// Handles the interrupt on the IRQ thread.
    fn handle(&self) -> IrqReturn;
}

/// Owns a registered IRQ, its callback and the GPIO that supplies the IRQ.
/// Drop clears any wake attachment and drains the IRQ before freeing callback data.
pub struct Threaded<T: Handler> {
    irq: GpioIrq,
    cookie: KBox<Cookie<T>>,
    wake: Option<Arc<Source>>,
}

struct Cookie<T> {
    handler: T,
    _id: u8,
}

impl<T: Handler> Threaded<T> {
    /// Requests a GPIO IRQ with the kernel's default (NULL) primary handler. The native Rust
    /// ThreadedRegistration requires a private IrqRequest and an explicit primary callback.
    pub fn new(irq: GpioIrq, flags: Flags, name: &'static CStr, handler: T) -> Result<Self> {
        let cookie = KBox::new(Cookie { handler, _id: 0 }, GFP_KERNEL)?;
        let data = core::ptr::from_ref(&*cookie).cast_mut().cast();
        // SAFETY: the box has reached its stable address. The callback sees initialized,
        // shared data and free_irq drains every invocation before the box can be dropped.
        to_result(unsafe {
            bindings::request_threaded_irq(
                irq.number,
                None,
                raw_handler(thread_fn::<T>),
                (flags.0 | bindings::IRQF_ONESHOT) as _,
                name.as_ptr().cast(),
                data,
            )
        })?;
        Ok(Self {
            irq,
            cookie,
            wake: None,
        })
    }

    /// Attaches this registered IRQ to the device's system-sleep wakeup source.
    pub fn attach_wake(&mut self, wake: &Wakeup) -> Result {
        if self.wake.is_some() || !wake.0.cleanup {
            return Err(EBUSY);
        }
        // SAFETY: both the wake source and IRQ are live and remain owned until clear.
        to_result(unsafe {
            bindings::dev_pm_set_wake_irq(device_raw(&*wake.0.dev), self.irq.number as i32)
        })?;
        self.wake = Some(wake.0.clone());
        Ok(())
    }
}

impl<T: Handler> Drop for Threaded<T> {
    fn drop(&mut self) {
        let data = core::ptr::from_ref(&*self.cookie).cast_mut().cast();
        // SAFETY: the optional wake registration, IRQ and exact cookie are all owned here.
        // free_irq also drains handlers queued between synchronize_irq and free_irq.
        unsafe {
            if let Some(wake) = &self.wake {
                bindings::dev_pm_clear_wake_irq(device_raw(&*wake.dev));
            }
            bindings::synchronize_irq(self.irq.number);
            bindings::free_irq(self.irq.number, data);
        }
    }
}

#[repr(transparent)]
#[cfi_encoding = "9irqreturn"]
struct RawReturn(u32);

type RawHandler = unsafe extern "C" fn(i32, *mut c_void) -> RawReturn;

fn raw_handler(handler: RawHandler) -> bindings::irq_handler_t {
    // SAFETY: the transparent return type has the same ABI as bindgen's integer, with the
    // enum spelling needed for the kernel's indirect-call kCFI check.
    Some(unsafe {
        core::mem::transmute::<RawHandler, unsafe extern "C" fn(i32, *mut c_void) -> u32>(handler)
    })
}

unsafe extern "C" fn thread_fn<T: Handler>(_: i32, data: *mut c_void) -> RawReturn {
    // SAFETY: request_threaded_irq installed this callback with a stable box of T as cookie.
    let cookie = unsafe { &*data.cast::<Cookie<T>>() };
    RawReturn(cookie.handler.handle() as u32)
}

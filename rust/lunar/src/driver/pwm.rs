// SPDX-License-Identifier: GPL-2.0
// Chip lifetime ported from mainline v7.3 rust/kernel/pwm.rs, in the ACK r75 style
// (android17-6.18-2026-06_r75, ca332eba048a); the callback interface is lunar's own.
// Changes: the waveform callbacks (6.13+) and `capture` are replaced by `request`, `free`,
// `apply` and `get_state` on `State` (`struct pwm_state`), which 6.12 and 6.18 both have;
// the callbacks pass a gate that unregistration closes, because 6.12's PWM core does not stop
// calling a removed chip (no `chip->operational`); the release callback chains to the
// `dev.release` that `pwmchip_alloc()` set, since `pwmchip_release()` is static; the chip's
// owner is the instantiating module; every PWM core call is in non-generic lunar code, since
// the core exports into the "PWM" namespace; `chip->atomic` is always false; `struct pwm_chip`
// is opaque (6.18 embeds a `struct cdev` that the bindings crate lacks), its fields are reached
// through `lunar_rust_helper_pwmchip_*` accessors.
// One source for both branches.

//! PWM chips.
//!
//! C header: [`include/linux/pwm.h`](srctree/include/linux/pwm.h)
//!
//! A driver implements [`PwmOps`] for its per-chip data, creates the chip with [`Chip::new`]
//! and registers it with [`UnregisteredChip::register`]; the chip is removed when the parent
//! device is unbound. The callbacks may sleep (`chip->atomic` is false) and are only called
//! while the chip is registered: after removal starts, new calls fail with ENODEV (`free` does
//! nothing) and unregistration waits for the calls in flight.
//!
//! For loadable modules only: [`UnregisteredChip::register`] makes the calling module the chip's
//! owner through its `__this_module`, which code built into vmlinux does not have (it would not
//! link).

use crate::ffi::{
    c_int,
    c_void, //
};
use crate::{
    bindings,
    device::{
        self,
        Bound, //
    },
    devres,
    prelude::*,
    sync::Completion, //
};
use core::{
    convert::Infallible,
    marker::PhantomData,
    ops::Deref,
    ptr::{
        self,
        NonNull, //
    },
    sync::atomic::{
        AtomicUsize,
        Ordering, //
    }, //
};
use kernel::{
    error::{
        from_err_ptr,
        to_result,
        Error,
        Result, //
    },
    str::CStr,
    types::{
        ARef,
        AlwaysRefCounted,
        Opaque, //
    }, //
};

// `THIS_MODULE` of the module that instantiates `UnregisteredChip::register`; see the debugfs
// file operations for why a generic function can name it and non-generic code must not.
#[allow(
    improper_ctypes,
    reason = "the lint depends on the opaque fields present in the kernel's generated module layout"
)]
extern "C" {
    static __this_module: Opaque<bindings::module>;
}

/// The polarity of a PWM signal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Polarity {
    /// High for the duty cycle, then low (`PWM_POLARITY_NORMAL`).
    Normal,
    /// Low for the duty cycle, then high (`PWM_POLARITY_INVERSED`).
    Inversed,
}

/// The state of one PWM channel: `struct pwm_state`, by value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    /// The period, in nanoseconds.
    pub period_ns: u64,
    /// The duty cycle, in nanoseconds.
    pub duty_cycle_ns: u64,
    /// The polarity.
    pub polarity: Polarity,
    /// Whether the output is enabled.
    pub enabled: bool,
    /// Whether only the power (the relative duty cycle) matters, not the phase.
    pub usage_power: bool,
}

impl State {
    fn from_raw(s: &bindings::pwm_state) -> Result<Self> {
        let polarity = match s.polarity {
            bindings::pwm_polarity_PWM_POLARITY_NORMAL => Polarity::Normal,
            bindings::pwm_polarity_PWM_POLARITY_INVERSED => Polarity::Inversed,
            _ => return Err(EINVAL),
        };
        Ok(State {
            period_ns: s.period,
            duty_cycle_ns: s.duty_cycle,
            polarity,
            enabled: s.enabled,
            usage_power: s.usage_power,
        })
    }

    fn to_raw(self) -> bindings::pwm_state {
        bindings::pwm_state {
            period: self.period_ns,
            duty_cycle: self.duty_cycle_ns,
            polarity: match self.polarity {
                Polarity::Normal => bindings::pwm_polarity_PWM_POLARITY_NORMAL,
                Polarity::Inversed => bindings::pwm_polarity_PWM_POLARITY_INVERSED,
            },
            enabled: self.enabled,
            usage_power: self.usage_power,
        }
    }
}

/// One PWM channel of a chip: `struct pwm_device`.
///
/// # Invariants
///
/// The wrapped `struct pwm_device` is valid for the lifetime of the reference.
#[repr(transparent)]
pub struct Device(Opaque<bindings::pwm_device>);

impl Device {
    /// # Safety
    ///
    /// `ptr` must be valid for the returned lifetime.
    unsafe fn from_raw<'a>(ptr: *mut bindings::pwm_device) -> &'a Self {
        // SAFETY: The caller guarantees validity; `Device` is transparent over the C struct.
        unsafe { &*ptr.cast::<Self>() }
    }

    fn as_raw(&self) -> *mut bindings::pwm_device {
        self.0.get()
    }

    /// Returns the index of the channel in its chip.
    pub fn hwpwm(&self) -> u32 {
        // SAFETY: `self.as_raw()` is valid by the type invariant.
        unsafe { (*self.as_raw()).hwpwm }
    }

    /// Returns the label the consumer requested the channel with, if any.
    pub fn label(&self) -> Option<&CStr> {
        // SAFETY: `self.as_raw()` is valid by the type invariant.
        let label = unsafe { (*self.as_raw()).label };
        if label.is_null() {
            return None;
        }
        // SAFETY: `label` is a NUL-terminated string that the PWM core keeps while the channel
        // is requested, which covers every callback that gets a `&Device`.
        Some(unsafe { CStr::from_char_ptr(label) })
    }
}

/// The callbacks of a PWM chip, implemented by its per-chip data.
///
/// All callbacks may sleep and get the bound parent device; they are not called once the chip
/// is being removed (see the module documentation).
pub trait PwmOps: 'static + Send + Sync + Sized {
    /// A consumer requests channel `pwm`. Optional.
    fn request(chip: &Chip<Self>, pwm: &Device, parent: &device::Device<Bound>) -> Result {
        let _ = (chip, pwm, parent);
        Ok(())
    }

    /// The consumer frees channel `pwm`. Optional.
    fn free(chip: &Chip<Self>, pwm: &Device, parent: &device::Device<Bound>) {
        let _ = (chip, pwm, parent);
    }

    /// Applies `state` to channel `pwm`.
    fn apply(
        chip: &Chip<Self>,
        pwm: &Device,
        state: &State,
        parent: &device::Device<Bound>,
    ) -> Result;

    /// Whether [`PwmOps::get_state`] is implemented; without it the chip has no `get_state`
    /// callback.
    const HAS_GET_STATE: bool = false;

    /// Reads the current hardware state of channel `pwm`.
    fn get_state(chip: &Chip<Self>, pwm: &Device, parent: &device::Device<Bound>) -> Result<State> {
        let _ = (chip, pwm, parent);
        Err(ENOTSUPP)
    }
}

/// Lets callbacks in until the chip is removed, then waits for the ones in flight.
///
/// `users` counts the callbacks in flight; its top bit, [`Gate::CLOSED`], is set by
/// [`Gate::close`] before it waits, after which no callback enters and the count only drops.
#[pin_data]
struct Gate {
    users: AtomicUsize,
    #[pin]
    drained: Completion,
}

/// A callback that passed the gate.
struct GateGuard<'a>(&'a Gate);

impl Gate {
    fn new() -> impl PinInit<Self, Error> {
        try_pin_init!(Gate {
            users: AtomicUsize::new(0),
            drained <- Completion::new(),
        })
    }

    const CLOSED: usize = 1 << (usize::BITS - 1);

    /// Enters, unless the gate is closed.
    fn enter(&self) -> Option<GateGuard<'_>> {
        let mut n = self.users.load(Ordering::Relaxed);
        loop {
            if n & Self::CLOSED != 0 {
                return None;
            }
            match self
                .users
                .compare_exchange_weak(n, n + 1, Ordering::Acquire, Ordering::Relaxed)
            {
                Ok(_) => return Some(GateGuard(self)),
                Err(cur) => n = cur,
            }
        }
    }

    /// Closes the gate and waits until no callback is in flight. Called once.
    fn close(&self) {
        if self.users.fetch_or(Self::CLOSED, Ordering::AcqRel) != 0 {
            self.drained.wait_for_completion();
        }
    }
}

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        // The last callback out after `close` wakes it; before `close` nobody waits.
        if self.0.users.fetch_sub(1, Ordering::AcqRel) == Gate::CLOSED | 1 {
            self.0.drained.complete_all();
        }
    }
}

/// What lunar keeps in the chip's private area: the gate, the release callback that
/// `pwmchip_alloc()` set, and the driver's data.
#[pin_data]
struct ChipData<T> {
    #[pin]
    gate: Gate,
    orig_release: Option<unsafe extern "C" fn(*mut bindings::device)>,
    #[pin]
    data: T,
}

/// The `pwm_ops` of chips with data `T`.
struct Adapter<T: PwmOps>(PhantomData<T>);

impl<T: PwmOps> Adapter<T> {
    const VTABLE: bindings::pwm_ops = {
        // SAFETY: `pwm_ops` is a table of optional function pointers; zero means "none".
        let mut ops: bindings::pwm_ops = unsafe { core::mem::zeroed() };
        ops.request = Some(Self::request_callback);
        ops.free = Some(Self::free_callback);
        ops.apply = Some(Self::apply_callback);
        if T::HAS_GET_STATE {
            ops.get_state = Some(Self::get_state_callback);
        }
        ops
    };

    /// Drops the chip's `ChipData<T>`, then frees the chip with the original release callback.
    ///
    /// # Safety
    ///
    /// Only called by the driver core, as the release callback of a chip device that
    /// [`Chip::new`] set up.
    unsafe extern "C" fn release_callback(dev: *mut bindings::device) {
        // SAFETY: `dev` is embedded in a `struct pwm_chip`.
        let chip = unsafe { bindings::pwmchip_from_dev(dev) };
        // SAFETY: `chip` is valid; its private area holds the `ChipData<T>` that `Chip::new`
        // initialized and that nothing uses any more (this is the last reference).
        let data = unsafe { raw::drvdata(chip) }.cast::<ChipData<T>>();
        // SAFETY: As above.
        let orig = unsafe { (*data).orig_release };
        // SAFETY: As above; dropped exactly once, here.
        unsafe { ptr::drop_in_place(data) };
        if let Some(release) = orig {
            // SAFETY: `release` is the callback that `pwmchip_alloc()` set for `dev`.
            unsafe { release(dev) };
        }
    }

    /// # Safety
    /// PWM core supplies live chip/device pointers for this registered T callback.
    unsafe extern "C" fn request_callback(
        chip: *mut bindings::pwm_chip,
        pwm: *mut bindings::pwm_device,
    ) -> c_int {
        // SAFETY: The PWM core passes a valid chip of ours and one of its channels.
        let (chip, pwm) = unsafe { (Chip::<T>::from_raw(chip), Device::from_raw(pwm)) };
        let Some(_guard) = chip.chip_data().gate.enter() else {
            return ENODEV.to_errno();
        };
        // SAFETY: The gate is open, so the chip is registered and its parent bound.
        let parent = unsafe { chip.bound_parent() };
        match T::request(chip, pwm, parent) {
            Ok(()) => 0,
            Err(e) => e.to_errno(),
        }
    }

    /// # Safety
    /// PWM core supplies live chip/device pointers for this registered T callback.
    unsafe extern "C" fn free_callback(
        chip: *mut bindings::pwm_chip,
        pwm: *mut bindings::pwm_device,
    ) {
        // SAFETY: The PWM core passes a valid chip of ours and one of its channels.
        let (chip, pwm) = unsafe { (Chip::<T>::from_raw(chip), Device::from_raw(pwm)) };
        let Some(_guard) = chip.chip_data().gate.enter() else {
            return;
        };
        // SAFETY: The gate is open, so the chip is registered and its parent bound.
        let parent = unsafe { chip.bound_parent() };
        T::free(chip, pwm, parent);
    }

    /// # Safety
    /// PWM core supplies live chip/device pointers for this registered T callback. The state pointer is readable for the call.
    unsafe extern "C" fn apply_callback(
        chip: *mut bindings::pwm_chip,
        pwm: *mut bindings::pwm_device,
        state: *const bindings::pwm_state,
    ) -> c_int {
        let (chip, pwm, state) =
            // SAFETY: The PWM core retains this chip and its channel throughout the callback.
            // `chip` was initialized by `Chip::new` for `T`; `state` is aligned, initialized and
            // readable without mutation for the duration of this call.
            unsafe { (Chip::<T>::from_raw(chip), Device::from_raw(pwm), &*state) };
        let Some(_guard) = chip.chip_data().gate.enter() else {
            return ENODEV.to_errno();
        };
        let state = match State::from_raw(state) {
            Ok(s) => s,
            Err(e) => return e.to_errno(),
        };
        // SAFETY: The gate is open, so the chip is registered and its parent bound.
        let parent = unsafe { chip.bound_parent() };
        match T::apply(chip, pwm, &state, parent) {
            Ok(()) => 0,
            Err(e) => e.to_errno(),
        }
    }

    /// # Safety
    /// PWM core supplies live chip/device pointers for this registered T callback. The state pointer is exclusively writable for the call.
    unsafe extern "C" fn get_state_callback(
        chip: *mut bindings::pwm_chip,
        pwm: *mut bindings::pwm_device,
        state: *mut bindings::pwm_state,
    ) -> c_int {
        // SAFETY: The PWM core passes a valid chip of ours and one of its channels. `state` is
        // only valid for writes (it may be uninitialized), so it stays a raw pointer.
        let (chip, pwm) = unsafe { (Chip::<T>::from_raw(chip), Device::from_raw(pwm)) };
        let Some(_guard) = chip.chip_data().gate.enter() else {
            return ENODEV.to_errno();
        };
        // SAFETY: The gate is open, so the chip is registered and its parent bound.
        let parent = unsafe { chip.bound_parent() };
        match T::get_state(chip, pwm, parent) {
            Ok(s) => {
                // SAFETY: `state` is valid for writes of a `struct pwm_state`; the whole struct
                // is written.
                unsafe { state.write(s.to_raw()) };
                0
            }
            Err(e) => e.to_errno(),
        }
    }
}

/// A PWM chip with driver data `T`: `struct pwm_chip`.
///
/// # Invariants
///
/// The wrapped chip was set up by [`Chip::new`]: its private area holds an initialized
/// `ChipData<T>` until the release callback drops it.
#[repr(transparent)]
pub struct Chip<T: PwmOps>(Opaque<bindings::pwm_chip>, PhantomData<T>);

/// Retained inventory type for a generic adapter's original C release callback.
#[doc(hidden)]
pub type ReleaseKcfiRecord = crate::hooks::KcfiRecord<unsafe extern "C" fn(*mut bindings::device)>;

impl<T: PwmOps> Chip<T> {
    /// # Safety
    ///
    /// `ptr` must be a chip set up by [`Chip::new`] for this `T`, valid for the returned
    /// lifetime.
    unsafe fn from_raw<'a>(ptr: *mut bindings::pwm_chip) -> &'a Self {
        // SAFETY: The caller guarantees validity; `Chip` is transparent over the C struct.
        unsafe { &*ptr.cast::<Self>() }
    }

    fn as_raw(&self) -> *mut bindings::pwm_chip {
        self.0.get()
    }

    fn chip_data(&self) -> &ChipData<T> {
        // SAFETY: By the type invariant, the private area holds an initialized `ChipData<T>`,
        // alive as long as the chip.
        unsafe { &*raw::drvdata(self.as_raw()).cast::<ChipData<T>>() }
    }

    /// Returns the number of channels.
    pub fn num_channels(&self) -> u32 {
        // SAFETY: `self.as_raw()` is valid.
        unsafe { bindings::pwmchip_npwm(self.as_raw()) }
    }

    /// Returns the chip's own device (the `pwmchipN` class device).
    pub fn device(&self) -> &device::Device {
        // SAFETY: `dev` is embedded in the valid chip; `device::Device` is transparent.
        unsafe { device::Device::from_raw(raw::dev(self.as_raw())) }
    }

    /// Returns the driver data.
    pub fn drvdata(&self) -> &T {
        &self.chip_data().data
    }

    /// # Safety
    ///
    /// The chip must be registered (the parent is then bound).
    unsafe fn bound_parent(&self) -> &device::Device<Bound> {
        let parent: &device::Device =
            // SAFETY: `self` retains the initialized chip, whose embedded device is valid.
            // `pwmchip_alloc()` set its parent. The parent stays alive and bound until its unbind
            // completes, and the devres action that removes this chip closes the gate and waits
            // for admitted callbacks before then, so the parent outlives this borrow. `Device`
            // transparently wraps `device`.
            unsafe { device::Device::from_raw((*raw::dev(self.as_raw())).parent) };
        // SAFETY: The caller guarantees that the chip is registered; registration is undone in
        // the parent's devres, before its unbind completes.
        unsafe { parent.as_bound() }
    }

    /// Allocates a chip with `num_channels` channels for `parent_dev`, with driver data from
    /// `data`. Register it with [`UnregisteredChip::register`].
    #[allow(
        clippy::new_ret_no_self,
        reason = "only Clippy checks the PinInit return type of this constructor"
    )]
    pub fn new<'a>(
        parent_dev: &'a device::Device<Bound>,
        num_channels: u32,
        data: impl PinInit<T, Error>,
    ) -> Result<UnregisteredChip<'a, T>> {
        let raw = raw::alloc(
            parent_dev,
            num_channels,
            core::mem::size_of::<ChipData<T>>(),
            core::mem::align_of::<ChipData<T>>(),
        )?;
        // SAFETY: `raw` is a new chip; its private area is large enough and aligned for
        // `ChipData<T>` (checked by `raw::alloc`).
        let slot = unsafe { raw::drvdata(raw) }.cast::<ChipData<T>>();
        // SAFETY: `raw` is a valid chip.
        let orig_release = unsafe { (*raw::dev(raw)).release };
        let init = try_pin_init!(ChipData {
            gate <- Gate::new(),
            orig_release,
            data <- data,
        });
        // SAFETY: `slot` is valid for writes of a `ChipData<T>` and is never moved: it is part
        // of the chip allocation.
        if let Err(e) = unsafe { init.__pinned_init(slot) } {
            // SAFETY: `raw` came from `raw::alloc` and is not used afterwards.
            unsafe { raw::put(raw) };
            return Err(e);
        }

        // SAFETY: `raw` is a valid chip that nothing else uses yet. `VTABLE` is a constant, so
        // `&Adapter::<T>::VTABLE` is promoted to a static.
        unsafe {
            (*raw::dev(raw)).release = Some(Adapter::<T>::release_callback);
            bindings::pwmchip_set_ops(raw, &Adapter::<T>::VTABLE);
        }

        // SAFETY: `raw` is non-null and its device holds the one reference that
        // `pwmchip_alloc()` returned, which the `ARef` takes over; the type invariant holds.
        let chip = unsafe { ARef::from_raw(NonNull::new_unchecked(raw.cast::<Self>())) };

        Ok(UnregisteredChip { chip, parent_dev })
    }
}

// SAFETY: Implements refcounting for `Chip` using the embedded `struct device`.
unsafe impl<T: PwmOps> AlwaysRefCounted for Chip<T> {
    #[inline]
    fn inc_ref(&self) {
        // SAFETY: `self` exists, so the embedded device has a non-zero refcount.
        unsafe { bindings::get_device(raw::dev(self.as_raw())) };
    }

    #[inline]
    unsafe fn dec_ref(obj: NonNull<Chip<T>>) {
        let chip = obj.cast::<bindings::pwm_chip>().as_ptr();
        // SAFETY: The refcount is non-zero; the last put calls the release callback.
        unsafe { bindings::put_device(raw::dev(chip)) };
    }
}

// SAFETY: The chip is reference counted and the C side synchronises its state; `T` is
// `Send + Sync`.
unsafe impl<T: PwmOps> Send for Chip<T> {}

// SAFETY: As above; Rust only reads the chip and hands out `&T`, and `T` is `Sync`.
unsafe impl<T: PwmOps> Sync for Chip<T> {}

/// A chip that is not registered yet; derefs to [`Chip`].
pub struct UnregisteredChip<'a, T: PwmOps> {
    chip: ARef<Chip<T>>,
    parent_dev: &'a device::Device<Bound>,
}

impl<T: PwmOps> UnregisteredChip<'_, T> {
    /// Registers the chip with the PWM core, owned by the calling module. The chip is removed
    /// when the parent device is unbound.
    pub fn register(self) -> Result<ARef<Chip<T>>> {
        let owner = ptr::addr_of!(__this_module)
            .cast_mut()
            .cast::<bindings::module>();
        // SAFETY: The chip is set up and not registered; `owner` is the module whose code its
        // callbacks are.
        unsafe { raw::add(self.chip.as_raw(), owner) }?;

        let registration = Registration {
            chip: self.chip.as_raw(),
            gate: &self.chip.chip_data().gate,
            _chip: ARef::clone(&self.chip),
        };
        devres::register::<_, Infallible>(self.parent_dev, registration, GFP_KERNEL)?;

        Ok(self.chip)
    }
}

impl<T: PwmOps> Deref for UnregisteredChip<'_, T> {
    type Target = Chip<T>;

    fn deref(&self) -> &Self::Target {
        &self.chip
    }
}

/// Removes a registered chip when the parent is unbound, then closes its gate.
///
/// Generic only over the reference that keeps the chip alive; the removal itself is
/// [`raw::remove_and_close`].
///
/// # Invariants
///
/// `chip` is a registered chip that `_chip` keeps alive; `gate` is the gate in its private area.
struct Registration<C: Send + Sync + 'static> {
    chip: *mut bindings::pwm_chip,
    gate: *const Gate,
    _chip: C,
}

// SAFETY: The pointers are only used in `drop`, from whatever thread devres releases on; the
// chip and its gate are thread safe.
unsafe impl<C: Send + Sync + 'static> Send for Registration<C> {}

impl<C: Send + Sync + 'static> Drop for Registration<C> {
    fn drop(&mut self) {
        // SAFETY: By the type invariant, `chip` is registered and `gate` valid.
        unsafe { raw::remove_and_close(self.chip, &*self.gate) };
    }
}

/// The PWM core calls, in non-generic code so that modules need no "PWM" namespace import.
mod raw {
    use super::*;

    /// `pwmchip_alloc()`, checking that the private area fits `size` bytes aligned to `align`.
    pub(super) fn alloc(
        parent: &device::Device<Bound>,
        npwm: u32,
        size: usize,
        align: usize,
    ) -> Result<*mut bindings::pwm_chip> {
        // SAFETY: `parent` is a valid device; the call returns a chip or an `ERR_PTR`.
        let chip = from_err_ptr(unsafe {
            bindings::pwmchip_alloc(crate::compat::device_raw(parent), npwm, size)
        })?;
        // SAFETY: `chip` is valid.
        if (unsafe { drvdata(chip) } as usize) % align != 0 {
            // SAFETY: `chip` came from `pwmchip_alloc()`.
            unsafe { put(chip) };
            return Err(EINVAL);
        }
        Ok(chip)
    }

    /// The chip's own device, `&chip->dev`.
    ///
    /// # Safety
    ///
    /// `chip` must be a valid chip.
    pub(super) unsafe fn dev(chip: *mut bindings::pwm_chip) -> *mut bindings::device {
        // SAFETY: The caller guarantees that `chip` is valid.
        unsafe { bindings::pwmchip_dev(chip) }
    }

    /// `pwmchip_get_drvdata()`.
    ///
    /// # Safety
    ///
    /// `chip` must be a valid chip.
    pub(super) unsafe fn drvdata(chip: *mut bindings::pwm_chip) -> *mut c_void {
        // SAFETY: The caller guarantees that `chip` is valid.
        unsafe { bindings::pwmchip_get_drvdata(chip) }
    }

    /// `pwmchip_put()`.
    ///
    /// # Safety
    ///
    /// `chip` must be an unregistered chip from `pwmchip_alloc()` that is not used afterwards.
    pub(super) unsafe fn put(chip: *mut bindings::pwm_chip) {
        // SAFETY: The caller guarantees it.
        unsafe { bindings::pwmchip_put(chip) }
    }

    /// `__pwmchip_add()`.
    ///
    /// # Safety
    ///
    /// `chip` must be set up by `Chip::new` and not registered.
    pub(super) unsafe fn add(
        chip: *mut bindings::pwm_chip,
        owner: *mut bindings::module,
    ) -> Result {
        // SAFETY: The caller guarantees it.
        to_result(unsafe { bindings::__pwmchip_add(chip, owner) })
    }

    /// `pwmchip_remove()`, then closes the gate and waits for the callbacks in flight.
    ///
    /// The chip is removed first, so that what the removal itself calls (such as `free` for
    /// channels exported through sysfs) still reaches the driver; 6.12's core can call a removed
    /// chip later (a consumer's `pwm_apply` or `pwm_put`), which the closed gate turns away.
    ///
    /// # Safety
    ///
    /// `chip` must be registered, `gate` its gate; called once.
    pub(super) unsafe fn remove_and_close(chip: *mut bindings::pwm_chip, gate: &Gate) {
        // SAFETY: The caller guarantees that `chip` is registered.
        unsafe { bindings::pwmchip_remove(chip) };
        gate.close();
    }
}

impl<T: PwmOps> Chip<T> {
    /// Inventory for the generic adapter's call to the original C release callback.
    /// Consumers retain this in a used `.rodata..lunar_external_indirect` static.
    #[doc(hidden)]
    pub const fn release_kcfi_record() -> ReleaseKcfiRecord {
        crate::hooks::KcfiRecord {
            function: Adapter::<T>::release_callback,
            caller: &b"pwmchip_release\0"[0],
        }
    }
}

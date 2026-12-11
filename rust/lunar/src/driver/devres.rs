// SPDX-License-Identifier: GPL-2.0
// Ported from ACK android17-6.18-2026-06_r75 (ca332eba048a) rust/kernel/devres.rs.
// Changes: crate paths (pin-init from kernel::init, Completion and rcu from crate::sync); 6.12
// has no devm_remove_action_nowarn() and keeps the node of devm_add_action() private, so the
// devres action is our own devres node (__devres_alloc_node()/devres_add(), removed with
// devres_destroy()); the node's data pointer can be disarmed, so that dropping a Devres whose
// action devres is about to release (nested devres) does not wait for that action (r75 waits and
// deadlocks); Opaque::try_ffi_init() instead of pin_init::Wrapper; Opaque::raw_get() (r75:
// cast_into()) and the ForeignOwnable pointers (const on 6.12, mutable on 6.18) go through
// crate::compat; doc examples are not built; lint attributes give a reason.

//! Devres abstraction
//!
//! [`Devres`] represents an abstraction for the kernel devres (device resource management)
//! implementation.

use crate::{
    bindings,
    device::{
        Bound,
        Device, //
    },
    prelude::*,
    revocable::{
        Revocable,
        RevocableGuard, //
    },
    sync::{
        rcu,
        Completion, //
    }, //
};
use core::{
    ptr,
    sync::atomic::{
        AtomicPtr,
        Ordering, //
    }, //
};
use ffi::{
    c_int,
    c_void, //
};
use kernel::{
    alloc::Flags,
    error::{
        Error,
        Result, //
    },
    types::{
        ARef,
        ForeignOwnable,
        Opaque,
        ScopeGuard, //
    }, //
};

/// The devres node of a devres action: `action(data)` runs when the device is unbound.
///
/// 6.12 has `devm_add_action()`, but its node and match function are private to
/// `drivers/base/devres.c`, and it has no `devm_remove_action_nowarn()`. [`Devres`] has to remove
/// its action without a warning when the action already runs, so the action is a devres node of
/// our own.
///
/// `data` is null once the action has been taken (by [`action_release`]) or disarmed (by
/// [`disarm_action`]); whoever swaps it to null first decides whether `action` runs.
#[repr(C)]
struct Action {
    action: unsafe extern "C" fn(*mut c_void),
    data: AtomicPtr<c_void>,
}

/// Release function of an [`Action`] node.
///
/// # Safety
///
/// `res` must point to an initialized [`Action`] whose `action` may be called with its `data`.
unsafe extern "C" fn action_release(_dev: *mut bindings::device, res: *mut c_void) {
    // SAFETY: By the safety requirements of this function, `res` points to an `Action`.
    let action = unsafe { &*res.cast::<Action>() };

    let data = action.data.swap(ptr::null_mut(), Ordering::AcqRel);
    if !data.is_null() {
        // SAFETY: By the safety requirements of this function, `action.action` may be called with
        // `action.data`, which nobody disarmed.
        unsafe { (action.action)(data) };
    }
}

/// Match function of an [`Action`] node: `match_data` points to the [`Action`] to find.
///
/// # Safety
///
/// `res` and `match_data` must point to initialized [`Action`]s.
unsafe extern "C" fn action_match(
    _dev: *mut bindings::device,
    res: *mut c_void,
    match_data: *mut c_void,
) -> c_int {
    // SAFETY: By the safety requirements of this function, `res` points to an `Action`.
    let action = unsafe { &*res.cast::<Action>() };
    // SAFETY: By the safety requirements of this function, `match_data` points to an `Action`.
    let key = unsafe { &*match_data.cast::<Action>() };

    c_int::from(
        action.action as usize == key.action as usize
            && action.data.load(Ordering::Relaxed) == key.data.load(Ordering::Relaxed),
    )
}

/// Adds a devres action to `dev`: `action(data)` is called once `dev` is unbound, unless the
/// action is removed with [`devm_remove_action_nowarn`] or disarmed with [`disarm_action`] before.
/// Returns the node.
///
/// # Safety
///
/// `action(data)` must be valid to call once, from any thread, until the action has run or has
/// been removed.
// Not inlined, so that the address of `action_release` (the key of the node) is only ever taken
// in the kernel image.
#[inline(never)]
unsafe fn devm_add_action(
    dev: &Device<Bound>,
    action: unsafe extern "C" fn(*mut c_void),
    data: *mut c_void,
) -> Result<*mut Action> {
    // SAFETY: `action_release` matches `dr_release_t`, and the name is a static C string.
    let res = unsafe {
        bindings::__devres_alloc_node(
            Some(action_release),
            core::mem::size_of::<Action>(),
            bindings::GFP_KERNEL,
            bindings::NUMA_NO_NODE,
            c"lunar::devres::Action".as_ptr().cast(),
        )
    };
    if res.is_null() {
        return Err(ENOMEM);
    }

    // SAFETY: `res` is a new allocation of at least `size_of::<Action>()` bytes, aligned for any
    // type (devres data is `ARCH_DMA_MINALIGN` aligned).
    unsafe {
        res.cast::<Action>().write(Action {
            action,
            data: AtomicPtr::new(data),
        })
    };

    // SAFETY: `dev` is a valid, bound device and `res` is an initialized devres node that has not
    // been added yet; devres owns it from now on.
    unsafe { bindings::devres_add(dev.as_raw(), res) };

    Ok(res.cast())
}

/// Removes a devres action added with [`devm_add_action`] without calling it.
///
/// Returns 0 if the action was removed and `-ENOENT` if it was not found, i.e. it already runs or
/// has run (6.18: `devm_remove_action_nowarn()`).
#[inline(never)]
fn devm_remove_action_nowarn(
    dev: &Device,
    action: unsafe extern "C" fn(*mut c_void),
    data: *mut c_void,
) -> c_int {
    let key = Action {
        action,
        data: AtomicPtr::new(data),
    };

    // SAFETY:
    // - `dev` is a valid device.
    // - `action_release` and `action_match` are the release and match functions of `Action`
    //   nodes; devres only calls `action_match` on nodes released by `action_release`, i.e.
    //   `Action`s, with `key`, which is valid for the duration of the call.
    // - `devres_destroy()` frees the node without calling `action_release`.
    unsafe {
        bindings::devres_destroy(
            dev.as_raw(),
            Some(action_release),
            Some(action_match),
            core::ptr::from_ref(&key).cast_mut().cast(),
        )
    }
}

/// Disarms the action of `node` if it has not been taken yet: `action_release` then does nothing.
///
/// Returns `true` if this call disarmed it and `false` if the action has been taken, i.e. it runs
/// or has run.
///
/// # Safety
///
/// `node` must be an [`Action`] node returned by [`devm_add_action`] with `data`, and it must not
/// have been freed: it was not removed, and if its action has been taken, the action has not
/// returned yet.
unsafe fn disarm_action(node: *mut Action, data: *mut c_void) -> bool {
    // SAFETY: By the safety requirements of this function, `node` is a valid `Action`.
    let node = unsafe { &*node };

    node.data
        .compare_exchange(data, ptr::null_mut(), Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// [`Devres`] inner data accessed from [`Devres::callback`].
#[pin_data]
struct Inner<T: Send> {
    #[pin]
    data: Revocable<T>,
    /// Tracks whether [`Devres::callback`] has been completed.
    #[pin]
    devm: Completion,
    /// Tracks whether revoking [`Self::data`] has been completed.
    #[pin]
    revoke: Completion,
}

/// This abstraction is meant to be used by subsystems to containerize [`Device`] bound resources to
/// manage their lifetime.
///
/// [`Device`] bound resources should be freed when either the resource goes out of scope or the
/// [`Device`] is unbound respectively, depending on what happens first. In any case, it is always
/// guaranteed that revoking the device resource is completed before the corresponding [`Device`]
/// is unbound.
///
/// To achieve that [`Devres`] registers a devres callback on creation, which is called once the
/// [`Device`] is unbound, revoking access to the encapsulated resource (see also [`Revocable`]).
///
/// After the [`Devres`] has been unbound it is not possible to access the encapsulated resource
/// anymore.
///
/// [`Devres`] users should make sure to simply free the corresponding backing resource in `T`'s
/// [`Drop`] implementation.
///
/// # Examples
///
/// ```ignore
/// use lunar::{
///     bindings,
///     device::{
///         Bound,
///         Device,
///     },
///     devres::Devres,
///     io::{
///         Io,
///         IoRaw,
///         PhysAddr,
///     },
/// };
/// use core::ops::Deref;
///
/// // See also [`pci::Bar`] for a real example.
/// struct IoMem<const SIZE: usize>(IoRaw<SIZE>);
///
/// impl<const SIZE: usize> IoMem<SIZE> {
///     /// # Safety
///     ///
///     /// [`paddr`, `paddr` + `SIZE`) must be a valid MMIO region that is mappable into the CPUs
///     /// virtual address space.
///     unsafe fn new(paddr: usize) -> Result<Self>{
///         // SAFETY: By the safety requirements of this function [`paddr`, `paddr` + `SIZE`) is
///         // valid for `ioremap`.
///         let addr = unsafe { bindings::ioremap(paddr as PhysAddr, SIZE) };
///         if addr.is_null() {
///             return Err(ENOMEM);
///         }
///
///         Ok(IoMem(IoRaw::new(addr as usize, SIZE)?))
///     }
/// }
///
/// impl<const SIZE: usize> Drop for IoMem<SIZE> {
///     fn drop(&mut self) {
///         // SAFETY: `self.0.addr()` is guaranteed to be properly mapped by `Self::new`.
///         unsafe { bindings::iounmap(self.0.addr() as *mut c_void); };
///     }
/// }
///
/// impl<const SIZE: usize> Deref for IoMem<SIZE> {
///    type Target = Io<SIZE>;
///
///    fn deref(&self) -> &Self::Target {
///         // SAFETY: The memory range stored in `self` has been properly mapped in `Self::new`.
///         unsafe { Io::from_raw(&self.0) }
///    }
/// }
/// # fn no_run(dev: &Device<Bound>) -> Result<(), Error> {
/// // SAFETY: Invalid usage for example purposes.
/// let iomem = unsafe { IoMem::<{ core::mem::size_of::<u32>() }>::new(0xBAAAAAAD)? };
/// let devres = KBox::pin_init(Devres::new(dev, iomem), GFP_KERNEL)?;
///
/// let res = devres.try_access().ok_or(ENXIO)?;
/// res.write8(0x42, 0x0);
/// # Ok(())
/// # }
/// ```
///
/// # Invariants
///
/// `Self::inner` is guaranteed to be initialized and is always accessed read-only.
#[pin_data(PinnedDrop)]
pub struct Devres<T: Send> {
    dev: ARef<Device>,
    /// Pointer to [`Self::devres_callback`].
    ///
    /// Has to be stored, since Rust does not guarantee to always return the same address for a
    /// function. However, the C API uses the address as a key.
    callback: unsafe extern "C" fn(*mut c_void),
    /// Contains all the fields shared with [`Self::callback`].
    // TODO: Replace with `UnsafePinned`, once available.
    //
    // Subsequently, the `drop_in_place()` in `Devres::drop` and `Devres::new` as well as the
    // explicit `Send` and `Sync' impls can be removed.
    #[pin]
    inner: Opaque<Inner<T>>,
    /// The devres node of the action; only used by `Drop` when removing the action fails.
    node: *mut Action,
}

impl<T: Send> Devres<T> {
    /// Creates a new [`Devres`] instance of the given `data`.
    ///
    /// The `data` encapsulated within the returned `Devres` instance' `data` will be
    /// (revoked)[`Revocable`] once the device is detached.
    pub fn new<'a, E>(
        device: &'a Device<Bound>,
        data: impl PinInit<T, E> + 'a,
    ) -> impl PinInit<Self, Error> + 'a
    where
        T: 'a,
        Error: From<E>,
    {
        // The parameter is not called `dev`: 6.18's `try_pin_init!` binds each initialized field by
        // its name, so in the initializers below `dev` would be the field.
        try_pin_init!(&this in Self {
            dev: device.into(),
            callback: Self::devres_callback,
            // INVARIANT: `inner` is properly initialized.
            inner <- {
                let init = try_pin_init!(Inner {
                    devm <- Completion::new(),
                    revoke <- Completion::new(),
                    data <- Revocable::new(data),
                }? Error);

                // SAFETY: `slot` is valid for writes and pinned (it is inside the pinned `Self`);
                // `__pinned_init` initializes it completely or returns an error.
                Opaque::try_ffi_init(move |slot: *mut Inner<T>| unsafe { init.__pinned_init(slot) })
            },
            // TODO: Replace with "initializer code blocks" [1] once available.
            //
            // [1] https://github.com/Rust-for-Linux/pin-init/pull/69
            node: {
                // SAFETY: `this` is a valid pointer to partially initialized memory.
                let inner = unsafe { &raw mut (*this.as_ptr()).inner };

                // SAFETY: `callback` has been initialized above.
                let callback = unsafe { (*this.as_ptr()).callback };

                // SAFETY:
                // - `device` is a valid bound device.
                // - `inner` is guaranteed to be a valid for the duration of the lifetime of `Self`.
                // - The action is not called until `this` has been properly initialized, because
                //   we require `device` (i.e. the *bound* device) to live at least as long as the
                //   returned `impl PinInit<Self, Error>`.
                // - `Self::drop` removes or disarms the action, or waits for it to complete.
                unsafe { devm_add_action(device, callback, inner.cast()) }.inspect_err(|_| {
                    let inner = crate::compat::opaque_get(inner);

                    // SAFETY: `inner` is a valid pointer to an `Inner<T>` and valid for both reads
                    // and writes.
                    unsafe { core::ptr::drop_in_place(inner) };
                })?
            },
        })
    }

    fn inner(&self) -> &Inner<T> {
        // SAFETY: By the type invairants of `Self`, `inner` is properly initialized and always
        // accessed read-only.
        unsafe { &*self.inner.get() }
    }

    fn data(&self) -> &Revocable<T> {
        &self.inner().data
    }

    #[allow(
        clippy::missing_safety_doc,
        reason = "Clippy may not lint this private callback for missing safety docs"
    )]
    unsafe extern "C" fn devres_callback(ptr: *mut c_void) {
        // SAFETY: In `Self::new` we've passed a valid pointer to `Inner` to `devm_add_action()`,
        // hence `ptr` must be a valid pointer to `Inner`.
        let inner = unsafe { &*ptr.cast::<Inner<T>>() };

        // Ensure that `inner` can't be used anymore after we signal completion of this callback.
        let inner = ScopeGuard::new_with_data(inner, |inner| inner.devm.complete_all());

        if !inner.data.revoke() {
            // If `revoke()` returns false, it means that `Devres::drop` already started revoking
            // `data` for us. Hence we have to wait until `Devres::drop` signals that it
            // completed revoking `data`.
            inner.revoke.wait_for_completion();
        }
    }

    fn inner_ptr(&self) -> *mut c_void {
        core::ptr::from_ref(self.inner()).cast_mut().cast()
    }

    fn remove_action(&self) -> bool {
        // The `action` and `data` pointers are the exact same ones as given to
        // `devm_add_action()` previously.
        devm_remove_action_nowarn(&self.dev, self.callback, self.inner_ptr()) == 0
    }

    /// Return a reference of the [`Device`] this [`Devres`] instance has been created with.
    pub fn device(&self) -> &Device {
        &self.dev
    }

    /// Obtain `&'a T`, bypassing the [`Revocable`].
    ///
    /// This method allows to directly obtain a `&'a T`, bypassing the [`Revocable`], by presenting
    /// a `&'a Device<Bound>` of the same [`Device`] this [`Devres`] instance has been created with.
    ///
    /// # Errors
    ///
    /// An error is returned if `dev` does not match the same [`Device`] this [`Devres`] instance
    /// has been created with.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// # #![cfg(CONFIG_PCI)]
    /// # use lunar::{device::Core, devres::Devres, pci};
    ///
    /// fn from_core(dev: &pci::Device<Core>, devres: Devres<pci::Bar<0x4>>) -> Result {
    ///     let bar = devres.access(dev.as_ref())?;
    ///
    ///     let _ = bar.read32(0x0);
    ///
    ///     // might_sleep()
    ///
    ///     bar.write32(0x42, 0x0);
    ///
    ///     Ok(())
    /// }
    /// ```
    pub fn access<'a>(&'a self, dev: &'a Device<Bound>) -> Result<&'a T> {
        if self.dev.as_raw() != dev.as_raw() {
            return Err(EINVAL);
        }

        // SAFETY: `dev` being the same device as the device this `Devres` has been created for
        // proves that `self.data` hasn't been revoked and is guaranteed to not be revoked as long
        // as `dev` lives; `dev` lives at least as long as `self`.
        Ok(unsafe { self.data().access() })
    }

    /// [`Devres`] accessor for [`Revocable::try_access`].
    pub fn try_access(&self) -> Option<RevocableGuard<'_, T>> {
        self.data().try_access()
    }

    /// [`Devres`] accessor for [`Revocable::try_access_with`].
    pub fn try_access_with<R, F: FnOnce(&T) -> R>(&self, f: F) -> Option<R> {
        self.data().try_access_with(f)
    }

    /// [`Devres`] accessor for [`Revocable::try_access_with_guard`].
    pub fn try_access_with_guard<'a>(&'a self, guard: &'a rcu::Guard) -> Option<&'a T> {
        self.data().try_access_with_guard(guard)
    }
}

// SAFETY: `Devres` can be send to any task, if `T: Send`.
unsafe impl<T: Send> Send for Devres<T> {}

// SAFETY: `Devres` can be shared with any task, if `T: Sync`.
unsafe impl<T: Send + Sync> Sync for Devres<T> {}

#[pinned_drop]
impl<T: Send> PinnedDrop for Devres<T> {
    fn drop(self: Pin<&mut Self>) {
        // SAFETY: When `drop` runs, it is guaranteed that nobody is accessing the revocable data
        // anymore, hence it is safe not to wait for the grace period to finish.
        if unsafe { self.data().revoke_nosync() } {
            // We revoked `self.data` before the devres action did, hence try to remove it.
            if !self.remove_action() {
                // The action is not on the device's list any more: the device is being unbound,
                // and devres either runs the action right now or will run it later in this unbind
                // (it moves all nodes to a private list first; this `Devres` may be dropped by an
                // action registered after it). Disarm it if it has not started, so that it never
                // touches `inner`; waiting for it would deadlock in the second case.
                //
                // SAFETY: `self.node` was returned by `devm_add_action()` with this data pointer
                // and was not removed. Devres frees it only after `action_release` returned, and an
                // action that has started cannot return before we complete `revoke` below.
                let disarmed = unsafe { disarm_action(self.node, self.inner_ptr()) };

                if !disarmed {
                    // The action runs concurrently, hence signal that `self.data` has been revoked
                    // by us successfully.
                    self.inner().revoke.complete_all();

                    // Wait for `Self::devres_callback` to be done using this object.
                    self.inner().devm.wait_for_completion();
                }
            }
        } else {
            // `Self::devres_callback` revokes `self.data` for us, hence wait for it to be done
            // using this object.
            self.inner().devm.wait_for_completion();
        }

        // INVARIANT: At this point it is guaranteed that `inner` can't be accessed any more.
        //
        // SAFETY: `inner` is valid for dropping.
        unsafe { core::ptr::drop_in_place(self.inner.get()) };
    }
}

/// Consume `data` and [`Drop::drop`] `data` once `dev` is unbound.
fn register_foreign<P>(dev: &Device<Bound>, data: P) -> Result
where
    P: ForeignOwnable + Send + 'static,
{
    let ptr = crate::compat::foreign_to_c(data.into_foreign());

    #[allow(
        clippy::missing_safety_doc,
        reason = "Clippy may not lint this local callback for missing safety docs"
    )]
    unsafe extern "C" fn callback<P: ForeignOwnable>(ptr: *mut c_void) {
        // SAFETY: `ptr` is the pointer to the `ForeignOwnable` leaked above and hence valid.
        drop(unsafe { P::from_foreign(crate::compat::foreign_from_c(ptr)) });
    }

    // SAFETY:
    // - `dev` is a valid and bound device.
    // - `ptr` is a valid pointer the `ForeignOwnable` devres takes ownership of; `callback`
    //   releases it once, from any thread (`P: Send`).
    unsafe { devm_add_action(dev, callback::<P>, ptr) }
        .map(|_| ())
        .inspect_err(|_| {
            // Like `devm_add_action_or_reset()`: on failure, release the `ForeignOwnable` now.
            //
            // SAFETY: The action has not been added, so `ptr` is still owned here.
            unsafe { callback::<P>(ptr) };
        })
}

/// Encapsulate `data` in a [`KBox`] and [`Drop::drop`] `data` once `dev` is unbound.
///
/// # Examples
///
/// ```ignore
/// use lunar::{device::{Bound, Device}, devres};
///
/// /// Registration of e.g. a class device, IRQ, etc.
/// struct Registration;
///
/// impl Registration {
///     fn new() -> Self {
///         // register
///
///         Self
///     }
/// }
///
/// impl Drop for Registration {
///     fn drop(&mut self) {
///        // unregister
///     }
/// }
///
/// fn from_bound_context(dev: &Device<Bound>) -> Result {
///     devres::register(dev, Registration::new(), GFP_KERNEL)
/// }
/// ```
pub fn register<T, E>(dev: &Device<Bound>, data: impl PinInit<T, E>, flags: Flags) -> Result
where
    T: Send + 'static,
    Error: From<E>,
{
    let data = KBox::pin_init(data, flags)?;

    register_foreign(dev, data)
}

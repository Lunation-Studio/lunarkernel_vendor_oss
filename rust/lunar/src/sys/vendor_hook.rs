// SPDX-License-Identifier: GPL-2.0

//! Android vendor hooks for Rust modules.
//!
//! Native declarations infer safe callback argument types from the audited
//! [`crate::hooks`] catalogue and need no C file. Their Rust probes are checked against
//! real C indirect callers by the build-time kCFI gate. Restricted native declarations
//! register through the final phase of [`crate::module!`]. See the crate README for syntax.
//!
//! The `bridge Name: hook as id(args: Type, ...) => handler;` form is explicitly
//! no-data: C owns registration (typically NULL), Rust ignores the ABI data slot,
//! and the marker has no Registration / restricted-registration implementation.
//! Its named handler receives only the typed hook arguments. Signature and kCFI
//! checks still compare the real C probe and emitted Rust trampoline.
//!
//! The legacy explicitly typed declaration attaches to a hook in two halves:
//!
//! - a small C file with one `LUNAR_RUST_VH(...)` or `LUNAR_RUST_RVH(...)` line per hook
//!   (`include/linux/lunar_rust_vh.h`), which defines the C probe and the register and unregister
//!   functions;
//! - [`vendor_hook!`](crate::vendor_hook!) or
//!   [`restricted_vendor_hook!`](crate::restricted_vendor_hook!) on the Rust side, which defines
//!   the function the probe calls and a marker type for [`Registration`] or
//!   [`register_restricted`].
//!
//! The probe is the only function the tracepoint calls indirectly, and it is C with the prototype
//! from the hook header, so its kCFI type is right by construction. The probe calls the Rust
//! function directly. The build repository checks the C probe and Rust trampoline signatures
//! from their object DWARF before stripping (see its `docs/design.md`, module static checks).
//! Use raw pointers and fixed-width integers (`c_int`, `u32`, `bool`, ...) as in the hook header;
//! `c_void` pointees are accepted with a wildcard note rather than a struct-name check.
//!
//! ```ignore
//! // foo_shim.c
//! #include <trace/hooks/mm.h>
//! #include <linux/lunar_rust_vh.h>
//! LUNAR_RUST_VH(android_vh_meminfo_proc_show,
//!               TP_PROTO(void *data, struct seq_file *m), TP_ARGS(data, m));
//! ```
//!
//! ```ignore
//! // foo_main.rs
//! use core::sync::atomic::{AtomicU64, Ordering};
//! use kernel::bindings;
//! use lunar::vendor_hook::{self, Registration};
//!
//! struct Hits(AtomicU64);
//!
//! lunar::vendor_hook! {
//!     /// Counts reads of /proc/meminfo.
//!     struct MeminfoShow: android_vh_meminfo_proc_show(data: &Hits, _m: *mut bindings::seq_file)
//!         => on_meminfo;
//! }
//! fn on_meminfo(data: &Hits, _m: *mut bindings::seq_file) {
//!     data.0.fetch_add(1, Ordering::Relaxed);
//! }
//!
//! let reg = Registration::<MeminfoShow>::new(Hits(AtomicU64::new(0)), GFP_KERNEL)?;
//! ```
//!
//! Restricted hooks (`android_rvh_*`) cannot be unregistered: after [`register_restricted`]
//! succeeds the module holds a reference on itself and cannot be unloaded, the data must be
//! `'static`, and the registration must be the last step of the module's init that can fail (a
//! failed init frees the module regardless, and the hook would then call freed code). A
//! restricted hook has at most two probes, both called in registration order; later probes
//! may overwrite earlier outputs (ACK android16-6.12-2026-03_r73,
//! kernel/tracepoint.c:839 and include/trace/hooks/vendor_hooks.h:38-49).
//! Native declarations use NULL C data and a permanent Rust static slot, because ACK rejects
//! late registrations with non-NULL data after enabling the static key
//! (kernel/tracepoint.c:897-898). Legacy callers retain
//! their existing C registration behavior.
//!
//! A module declared with `permanent: true` in [`crate::module!`] can attach a normal native
//! hook as `vendor_hook! { permanent struct H: android_vh_foo(data: &D, arg) => handler; }` and
//! [`Permanent`], as C `register_trace_android_vh_foo(probe, NULL)` in a module without
//! `module_exit`: the data sits in the same static slot, and detaching does not wait.

use crate::ffi::c_int;
use core::marker::PhantomData;
use kernel::{
    alloc::Flags,
    error::to_result,
    prelude::*, //
};

/// A normal vendor hook (`android_vh_*`), declared with [`vendor_hook!`](crate::vendor_hook!).
///
/// # Safety
///
/// [`VendorHook::register`] and [`VendorHook::unregister`] must use this hook's matching
/// tracepoint/probe pair and preserve the C registration and synchronized-unregistration
/// protocol, directly or through the legacy `LUNAR_RUST_VH` bridge. The probe must interpret
/// the retained `data` pointer as `*const Self::Data` and obey its callback argument contract.
pub unsafe trait VendorHook {
    /// What the callback gets as `data`. The hook may run on any CPU at the same time.
    type Data: Send + Sync + 'static;

    /// Attaches the probe of this hook with `data`.
    ///
    /// # Safety
    ///
    /// `data` must stay valid until [`VendorHook::unregister`] with the same pointer has returned.
    unsafe fn register(data: *const Self::Data) -> c_int;

    /// Detaches the probe registered with `data` and waits until no CPU is still inside it.
    ///
    /// # Safety
    ///
    /// The probe must have been registered with `data`.
    unsafe fn unregister(data: *const Self::Data);
}

/// A restricted vendor hook (`android_rvh_*`), declared with
/// [`restricted_vendor_hook!`](crate::restricted_vendor_hook!).
///
/// # Safety
///
/// [`RestrictedVendorHook::register`] must preserve this hook's C registration and module-pin
/// protocol, directly or through the legacy `LUNAR_RUST_RVH` bridge. Its probe must recover
/// exactly `Self::Data`, from the retained pointer or a permanent native static slot, and
/// obey its callback argument contract.
pub unsafe trait RestrictedVendorHook {
    /// What the callback gets as `data`. The hook may run on any CPU at the same time.
    type Data: Send + Sync + 'static;

    /// Attaches the probe of this hook with `data`, for good.
    ///
    /// # Safety
    ///
    /// `data` must stay valid for as long as the kernel runs.
    unsafe fn register(data: *const Self::Data) -> c_int;
}

/// A native restricted hook whose probe belongs to a known module.
///
/// # Safety
///
/// The owner must be the module defining the probe. Successful registration
/// pins that owner and preserves the RestrictedVendorHook data contract.
#[doc(hidden)]
pub unsafe trait FinalRestrictedHook: RestrictedVendorHook {
    /// Identifies the probe's defining module; NULL for builtins.
    fn owner() -> *mut crate::bindings::module;
}

/// A prepared restricted registration, evaluated before the irreversible init phase.
#[doc(hidden)]
pub struct FinalHook {
    data: *const crate::ffi::c_void,
    owner: fn() -> *mut crate::bindings::module,
    register: unsafe fn(*const crate::ffi::c_void) -> c_int,
}

impl FinalHook {
    /// Prepares static data without registering or pinning anything.
    pub fn new<H: FinalRestrictedHook>(data: &'static H::Data) -> Self {
        #[inline(never)]
        unsafe fn register<H: FinalRestrictedHook>(data: *const crate::ffi::c_void) -> c_int {
            // Keep the erased-signature thunk distinct from H::register. LLVM otherwise
            // aliases this forwarding function to the typed method, retaining the typed
            // kCFI hash at a call site that expects the erased function's hash.
            let data = core::hint::black_box(data);
            // SAFETY: FinalHook::new records exactly H's static data and matching function.
            unsafe { H::register(data.cast()) }
        }
        Self {
            data: (data as *const H::Data).cast(),
            owner: H::owner,
            register: register::<H>,
        }
    }

    /// Registers only when this init owns the probe and its static data.
    ///
    /// # Safety
    ///
    /// After the first success the caller must never fail init or release module resources.
    /// Only lunar::module!'s final phase should call this function.
    pub unsafe fn register(&self, module: &'static crate::ThisModule) -> Result {
        if (self.owner)() != module.as_ptr() {
            return Err(kernel::error::code::EINVAL);
        }
        // SAFETY: static Data and matching H are retained; the caller guarantees final init.
        to_result(unsafe { (self.register)(self.data) })
    }
}

/// Degradation policy for modules declaring native restricted hooks in `lunar::module!`.
pub trait RestrictedModule: crate::Module {
    /// Whether the module registers its restricted hooks, asked once after init.
    ///
    /// The default is `true`. With `false`, `lunar::module!` registers none of them and does not
    /// pin the module, which then unloads as usual: for a module that found nothing to do (the C
    /// `if (!enabled) return 0;` before the `register_trace_android_rvh_*()` calls).
    fn active(&self) -> bool {
        true
    }

    /// Disables hook functionality after a later registration fails.
    ///
    /// Already registered probes can run concurrently. Publish the disabled state with
    /// the synchronization their bodies use; resources remain owned by the pinned module.
    fn disable(&mut self);

    /// Runs after all restricted hooks have registered. Failure disables functionality
    /// while retaining the pinned module and resources; it can never fail module init.
    fn after_restricted(&mut self) -> crate::error::Result {
        Ok(())
    }
}

enum Storage<T: 'static> {
    Owned(Pin<KBox<T>>),
    Static(&'static T),
}

impl<T> Storage<T> {
    fn as_ptr(&self) -> *const T {
        match self {
            Storage::Owned(data) => &**data,
            Storage::Static(data) => *data,
        }
    }
}

/// A registered normal vendor hook. Dropping it detaches the probe and waits until no CPU is still
/// running it, then drops the data.
///
/// `Drop` is the only thing that detaches the probe. Do not `mem::forget` or otherwise leak one
/// in a module that can be unloaded or whose init can still fail: the probe then stays attached
/// while the kernel frees the module.
pub struct Registration<H: VendorHook> {
    data: Storage<H::Data>,
    _hook: PhantomData<H>,
}

impl<H: VendorHook> Registration<H> {
    /// Allocates the data and attaches the hook with it.
    pub fn new(data: H::Data, flags: Flags) -> Result<Self> {
        Self::register(Storage::Owned(KBox::pin(data, flags)?))
    }

    /// Like [`new`](Self::new), for data that has to be initialized in place (a lock, say).
    ///
    /// A plain value is not used as an initializer here because 6.12 and 6.18 disagree on the
    /// error type a plain value initializes with.
    pub fn pin_init(init: impl PinInit<H::Data, Error>, flags: Flags) -> Result<Self> {
        Self::register(Storage::Owned(KBox::try_pin_init(init, flags)?))
    }

    /// Attaches the hook with static data.
    pub fn new_static(data: &'static H::Data) -> Result<Self> {
        Self::register(Storage::Static(data))
    }

    fn register(data: Storage<H::Data>) -> Result<Self> {
        // SAFETY: `data` is pinned or static and is owned by the returned `Registration`, whose
        // `Drop` unregisters before the data goes away. On failure nothing was registered.
        to_result(unsafe { H::register(data.as_ptr()) })?;
        Ok(Self {
            data,
            _hook: PhantomData,
        })
    }
}

impl<H: VendorHook> Drop for Registration<H> {
    fn drop(&mut self) {
        // SAFETY: `register` attached the probe with this pointer. `unregister` returns only when
        // no CPU can still be inside the probe, so the data (dropped after this) is unused.
        unsafe { H::unregister(self.data.as_ptr()) };
    }
}

/// Attaches a restricted vendor hook for good.
///
/// On success the module can no longer be unloaded.
///
/// # Safety
///
/// The caller must be the init function of the module that defines `H`, and after a successful
/// call that init must not fail: a failed init frees the module even though it holds a reference
/// on itself, and the hook, which cannot be detached, would then call freed code. Calling this as
/// the last fallible step of init and returning `Ok` right after meets this.
pub unsafe fn register_restricted<H: RestrictedVendorHook>(data: &'static H::Data) -> Result {
    // SAFETY: `data` is `'static`; the module stays loaded by the caller's guarantee.
    to_result(unsafe { H::register(data) })
}

/// A normal native vendor hook that a permanent module attaches with NULL C data.
///
/// # Safety
///
/// [`PermanentHook::register`] must publish `data` in the probe's static slot before it attaches
/// this hook's probe with NULL data, and never replace or clear a published pointer.
/// [`PermanentHook::unregister`] must detach the same probe with NULL data.
#[doc(hidden)]
pub unsafe trait PermanentHook {
    /// What the callback gets as `data`. The hook may run on any CPU at the same time.
    type Data: Send + Sync + 'static;

    /// Publishes `data` and attaches the probe of this hook.
    ///
    /// # Safety
    ///
    /// The probe's module must be permanent (the caller holds its [`Forever`] token).
    ///
    /// [`Forever`]: crate::module::Forever
    unsafe fn register(data: &'static Self::Data) -> c_int;

    /// Detaches the probe without waiting for CPUs still inside it.
    ///
    /// # Safety
    ///
    /// [`PermanentHook::register`] must have succeeded.
    unsafe fn unregister();
}

/// A normal vendor hook attached by a permanent module, declared with
/// `vendor_hook! { permanent struct .. }`.
///
/// C registers such a hook with `register_trace_android_vh_foo(probe, NULL)` and finds its data
/// elsewhere. Here the data goes into a static slot of the hook, once per data pointer: the
/// first [`register`](Self::register) publishes it, a later one with the same pointer succeeds,
/// one with another pointer fails with `EBUSY`. The slot is never cleared, so a probe that runs
/// while or after the hook detaches still finds the data.
///
/// Dropping it detaches the probe as C `unregister_trace_android_vh_foo(probe, NULL)` does: the
/// result is ignored and nothing waits for CPUs still inside the probe
/// (`tracepoint_synchronize_unregister()` is not called), and the module is not pinned. This is
/// sound because only a permanent module has the [`Forever`](crate::module::Forever) token: its
/// probe code is freed only after a failed init, which waits for an RCU grace period first, and
/// the data is `'static`. Do not `mem::forget` one in an init that can still fail: the probe then
/// stays attached while the kernel frees the module (as with a forgotten [`Registration`]).
pub struct Permanent<H: PermanentHook> {
    _hook: PhantomData<H>,
}

impl<H: PermanentHook> Permanent<H> {
    /// Publishes `data` and attaches the hook.
    ///
    /// `EBUSY` when the hook's slot already holds other data; otherwise the error of
    /// `tracepoint_probe_register()` (`EEXIST` while this hook is attached).
    pub fn register(data: &'static H::Data, _forever: crate::module::Forever) -> Result<Self> {
        // SAFETY: the token proves that this module, which defines H's probe, is permanent.
        to_result(unsafe { H::register(data) })?;
        Ok(Self { _hook: PhantomData })
    }
}

impl<H: PermanentHook> Drop for Permanent<H> {
    fn drop(&mut self) {
        // SAFETY: `register` succeeded for this value.
        unsafe { H::unregister() };
    }
}

/// Declares the Rust side of a normal vendor hook.
///
/// ```ignore
/// lunar::vendor_hook! {
///     /// Docs.
///     pub struct MyHook: android_vh_foo(data: &MyData, p: *mut bindings::task_struct, x: c_int)
///         => on_foo;
/// }
/// fn on_foo(data: &MyData, p: *mut bindings::task_struct, x: c_int) {
///     // The ordinary function retains the declared parameter types.
/// }
/// ```
///
/// The parameters after `data` must match the hook's `TP_PROTO` in order and type. The module
/// also needs `LUNAR_RUST_VH(android_vh_foo, TP_PROTO(void *data, ...), TP_ARGS(data, ...))` in a
/// C file. `struct MyHook: android_vh_foo as my_foo(...)` goes with
/// `LUNAR_RUST_VH_AS(my_foo, android_vh_foo, ...)` instead: the global symbols are then named after
/// `my_foo`, so that two features which can both be built into vmlinux can use the same hook. The body runs in the hook's context (often atomic): it must not sleep unless the hook
/// allows it, and a panic is a kernel BUG.
///
/// `permanent struct H: android_vh_foo as my_foo(data: &D, arg, ..) => handler;` (with or
/// without `as`) declares a native hook for [`Permanent`]; the hook table lists the hooks that
/// allow it.
#[macro_export]
macro_rules! vendor_hook {
    ($(#[$meta:meta])* $vis:vis permanent struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $id @permanent;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    ($(#[$meta:meta])* $vis:vis permanent struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $hook @permanent;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    // C owns NULL registration and lifetime. This form deliberately implements neither
    // VendorHook nor RestrictedVendorHook, and never converts the ABI data pointer to a reference.
    ($(#[$meta:meta])* $vis:vis bridge $name:ident:
     $hook:ident as $id:ident ($($arg:ident: $arg_ty:ty),* $(,)?) => $handler:path;) => {
        $(#[$meta])*
        $vis struct $name;
        const _: () = {
            #[export_name = concat!("lunar_rust_vh_", stringify!($id))]
            extern "C" fn trampoline(_data: *mut $crate::ffi::c_void $(, $arg: $arg_ty)*) {
                const _: fn($($arg_ty),*) = $handler;
                $handler($($arg),*)
            }
        };
    };

    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $id;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $hook;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty $(, $arg:ident: $arg_ty:ty)* $(,)?) => $handler:path;) => {
        $crate::vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $id ($data: &$data_ty $(, $arg: $arg_ty)*) {
                const _: fn(&$data_ty $(, $arg_ty)*) = $handler;
                $handler($data $(, $arg)*)
            }
        }
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty $(, $arg:ident: $arg_ty:ty)* $(,)?) => $handler:path;) => {
        $crate::vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $hook ($data: &$data_ty $(, $arg: $arg_ty)*) {
                const _: fn(&$data_ty $(, $arg_ty)*) = $handler;
                $handler($data $(, $arg)*)
            }
        }
    };

    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) $body:block) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $id;
            ($data: &$data_ty, $($arg),+), $body);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) $body:block) => {
        $crate::vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $hook ($data: &$data_ty, $($arg),+) $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident :
            $hook:ident as $id:ident
            ( $data:ident : & $data_ty:ty $(, $arg:ident : $arg_ty:ty)* $(,)? )
            $body:block
    ) => {
        $(#[$meta])*
        $vis struct $name;

        const _: () = {
            extern "C" {
                #[link_name = concat!("lunar_rust_vh_", stringify!($id), "_register")]
                fn c_register(data: *mut $crate::ffi::c_void) -> $crate::ffi::c_int;
                #[link_name = concat!("lunar_rust_vh_", stringify!($id), "_unregister")]
                fn c_unregister(data: *mut $crate::ffi::c_void);
            }

            #[export_name = concat!("lunar_rust_vh_", stringify!($id))]
            extern "C" fn trampoline(data: *mut $crate::ffi::c_void $(, $arg: $arg_ty)*) {
                // SAFETY: the probe passes the pointer that `Registration` registered, which
                // points to a `$data_ty` that stays valid until the probe is unregistered.
                let $data: &$data_ty = unsafe { &*data.cast::<$data_ty>() };
                $body
            }

            // SAFETY: `c_register` and `c_unregister` are the `LUNAR_RUST_VH` functions of this
            // hook, whose probe calls `trampoline`, which reads `data` as `*const $data_ty`.
            unsafe impl $crate::vendor_hook::VendorHook for $name {
                type Data = $data_ty;

                unsafe fn register(data: *const $data_ty) -> $crate::ffi::c_int {
                    // SAFETY: the caller keeps `data` valid until `unregister`.
                    unsafe { c_register(data.cast_mut().cast()) }
                }

                unsafe fn unregister(data: *const $data_ty) {
                    // SAFETY: the caller registered the probe with `data`.
                    unsafe { c_unregister(data.cast_mut().cast()) }
                }
            }
        };
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident :
            $hook:ident ( $data:ident : & $data_ty:ty $(, $arg:ident : $arg_ty:ty)* $(,)? )
            $body:block
    ) => {
        $crate::vendor_hook! {
            $(#[$meta])*
            $vis struct $name: $hook as $hook ( $data: & $data_ty $(, $arg: $arg_ty)* ) $body
        }
    };
}

/// Declares the Rust side of a restricted vendor hook (`android_rvh_*`).
///
/// Native declarations omit raw argument types, use the audited hook catalogue, and register
/// in the final phase of [`crate::module!`]. The explicitly typed legacy form needs
/// `LUNAR_RUST_RVH(...)` in a C file and attaches the hook with
/// [`register_restricted`](crate::vendor_hook::register_restricted).
#[macro_export]
macro_rules! restricted_vendor_hook {
    // C owns NULL registration and lifetime. This form deliberately implements neither
    // VendorHook nor RestrictedVendorHook, and never converts the ABI data pointer to a reference.
    ($(#[$meta:meta])* $vis:vis bridge $name:ident:
     $hook:ident as $id:ident ($($arg:ident: $arg_ty:ty),* $(,)?) => $handler:path;) => {
        $(#[$meta])*
        $vis struct $name;
        const _: () = {
            #[export_name = concat!("lunar_rust_vh_", stringify!($id))]
            extern "C" fn trampoline(_data: *mut $crate::ffi::c_void $(, $arg: $arg_ty)*) {
                const _: fn($($arg_ty),*) = $handler;
                $handler($($arg),*)
            }
        };
    };

    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $id;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) => $handler:path;) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $hook;
            ($data: &$data_ty, $($arg),+), [$handler]);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty $(, $arg:ident: $arg_ty:ty)* $(,)?) => $handler:path;) => {
        $crate::restricted_vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $id ($data: &$data_ty $(, $arg: $arg_ty)*) {
                const _: fn(&$data_ty $(, $arg_ty)*) = $handler;
                $handler($data $(, $arg)*)
            }
        }
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty $(, $arg:ident: $arg_ty:ty)* $(,)?) => $handler:path;) => {
        $crate::restricted_vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $hook ($data: &$data_ty $(, $arg: $arg_ty)*) {
                const _: fn(&$data_ty $(, $arg_ty)*) = $handler;
                $handler($data $(, $arg)*)
            }
        }
    };

    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident as $id:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) $body:block) => {
        $crate::__lunar_hook_table!($hook, [$($meta),*] $vis struct $name as $id;
            ($data: &$data_ty, $($arg),+), $body);
    };
    ($(#[$meta:meta])* $vis:vis struct $name:ident:
     $hook:ident ($data:ident: &$data_ty:ty, $($arg:ident),+ $(,)?) $body:block) => {
        $crate::restricted_vendor_hook! { $(#[$meta])* $vis struct $name:
            $hook as $hook ($data: &$data_ty, $($arg),+) $body }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident :
            $hook:ident as $id:ident
            ( $data:ident : & $data_ty:ty $(, $arg:ident : $arg_ty:ty)* $(,)? )
            $body:block
    ) => {
        $(#[$meta])*
        $vis struct $name;

        const _: () = {
            extern "C" {
                #[link_name = concat!("lunar_rust_vh_", stringify!($id), "_register")]
                fn c_register(data: *mut $crate::ffi::c_void) -> $crate::ffi::c_int;
            }

            #[export_name = concat!("lunar_rust_vh_", stringify!($id))]
            extern "C" fn trampoline(data: *mut $crate::ffi::c_void $(, $arg: $arg_ty)*) {
                // SAFETY: the probe passes the `'static` pointer given to `register_restricted`.
                let $data: &$data_ty = unsafe { &*data.cast::<$data_ty>() };
                $body
            }

            // SAFETY: `c_register` is the `LUNAR_RUST_RVH` function of this hook, whose probe
            // calls `trampoline`, which reads `data` as `*const $data_ty`.
            unsafe impl $crate::vendor_hook::RestrictedVendorHook for $name {
                type Data = $data_ty;

                unsafe fn register(data: *const $data_ty) -> $crate::ffi::c_int {
                    // SAFETY: the caller keeps `data` valid for good.
                    unsafe { c_register(data.cast_mut().cast()) }
                }
            }
        };
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident :
            $hook:ident ( $data:ident : & $data_ty:ty $(, $arg:ident : $arg_ty:ty)* $(,)? )
            $body:block
    ) => {
        $crate::restricted_vendor_hook! {
            $(#[$meta])*
            $vis struct $name: $hook as $hook ( $data: & $data_ty $(, $arg: $arg_ty)* ) $body
        }
    };
}

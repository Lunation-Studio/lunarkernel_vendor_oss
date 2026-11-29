// SPDX-License-Identifier: GPL-2.0

//! Audited, callback-local vendor hook arguments and native probe declarations.
//!
//! `vendor_hook! { struct H: android_vh_tune_swappiness(data: &Data, value) => handler; }`
//! selects a table entry. The named handler must match its exact argument types. It is an ordinary
//! safe function with borrowed parameters, so no borrow can escape the invocation.
//! The older form with explicit argument types continues to select the legacy C bridge.
//!
//! The table uses bindgen's exact integer spellings, checks each iterator prototype
//! at compile time without retaining an iterator relocation, and fixes probe return
//! types to unit. Enum entries must use a cfi_encoding wrapper at the probe boundary
//! and explicitly convert to the iterator's bindgen integer type. Equal integer widths
//! alone never establish enum ABI identity: the build gate checks the real C caller.

use crate::bindings;
use kernel::{
    str::CStr,
    types::Opaque, //
};

/// Build-gate inventory, independent of probe symbol names (two arm64 words).
///
/// The C caller points to the first byte of a NUL-terminated string. Local records stay
/// in .rodata..lunar_kcfi in member objects and linked modules; they export no kernel symbol.
#[doc(hidden)]
#[repr(C)]
pub struct KcfiRecord<F> {
    /// Exact callback address, retaining its kCFI entry prefix.
    pub function: F,
    /// Real C function containing the checked indirect call.
    pub caller: &'static u8,
}

/// A local indirect call checked against the emitted entry hash of a concrete target.
/// Both function pointers must resolve inside the same Rust leaf object. The build gate
/// still enumerates branches independently; these records never define the expected set.
#[doc(hidden)]
#[repr(C)]
pub struct LocalCallRecord {
    /// Function containing exactly one checked indirect branch.
    pub function: *const (),
    /// Concrete target with the callback's exact function-pointer type.
    pub reference: *const (),
}

// SAFETY: these immutable code pointers are only inspected by the build tool, never dereferenced.
unsafe impl Sync for LocalCallRecord {}

/// Retains a local caller and concrete function target for the indirect-call gate.
/// This exports no kernel symbol and does not call either function.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! local_indirect {
    ($function:path => $reference:path) => {
        const _: () = {
            #[used]
            #[link_section = ".rodata..lunar_local_indirect"]
            static RECORD: $crate::hooks::LocalCallRecord = $crate::hooks::LocalCallRecord {
                function: $function as *const (),
                reference: $reference as *const (),
            };
        };
    };
}

/// Incoming callback inventory with the exact exported alias, even after LLVM folding.
#[doc(hidden)]
#[repr(C)]
pub struct NamedKcfiRecord<F> {
    /// Exact callback address, retaining its kCFI entry prefix.
    pub function: F,
    /// Real C caller or type reference.
    pub caller: &'static u8,
    /// Exact callback symbol, independent of all other aliases at its address.
    pub name: &'static u8,
}

/// Artifact-local declaration of a shared indirect caller and its logical C identity.
/// Strings let a module refer to a builtin caller without adding an imported kernel symbol.
#[doc(hidden)]
#[repr(C)]
pub struct IndirectCallRecord {
    /// Exact symbol containing the checked indirect branch.
    pub caller: &'static u8,
    /// C function whose entry hash defines the callback ABI.
    pub reference: &'static u8,
    /// Original stock function to which module comparison attributes this call.
    pub logical: &'static u8,
}

/// Registers an indirect caller, its concrete C type reference, and its stock identity.
/// Both the build gate and module comparison verify the actual caller instructions.
#[macro_export]
#[allow_internal_unsafe]
macro_rules! indirect_call {
    (local $function:path: $ty:ty; caller: $caller:literal; reference: $reference:literal; logical: $logical:literal;) => {
        const _: () = {
            #[used]
            #[link_section = ".rodata..lunar_external_indirect"]
            static RECORD: $crate::hooks::KcfiRecord<$ty> = $crate::hooks::KcfiRecord {
                function: $function, caller: &concat!($reference, "\0").as_bytes()[0],
            };
            $crate::indirect_call! { static ROUTE; caller: $caller; reference: $reference; logical: $logical; }
        };
    };
    (static $name:ident; caller: $caller:literal; reference: $reference:literal; logical: $logical:literal;) => {
        #[used]
        #[export_name = concat!("lunar_call_route.", module_path!(), "::", stringify!($name))]
        #[link_section = ".rodata..lunar_call_routes"]
        static $name: $crate::hooks::IndirectCallRecord = $crate::hooks::IndirectCallRecord {
            caller: &concat!($caller, "\0").as_bytes()[0],
            reference: &concat!($reference, "\0").as_bytes()[0],
            logical: &concat!($logical, "\0").as_bytes()[0],
        };
    };
}

#[path = "hooks/out.rs"]
mod output;

pub use output::Out;

/// C enum identity retained alongside bindgen's underlying integer representation.
///
/// # Safety
///
/// Implementations must be transparent over Repr and encode the named C enum for kCFI.
/// A table entry checks its iterator with Repr and its probe with the enum wrapper;
/// the build gate additionally checks the real C call, including the enum's name.
#[doc(hidden)]
pub unsafe trait CEnum: Copy {
    /// Bindgen's integer representation of the C enum.
    type Repr: Copy;
    /// The C tag, without the enum keyword.
    const C_NAME: &'static str;
}

/// Declares an audited enum ABI wrapper for a hook table entry.
///
/// The encoding is the Itanium source-name (decimal byte length followed by the C tag).
/// # Safety
///
/// The caller must supply the exact C tag, encoding and bindgen representation. This is
/// table plumbing, requiring an explicit unsafe marker at the invocation.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
#[allow_internal_unstable(cfi_encoding)]
macro_rules! __lunar_hook_enum {
    (unsafe; $(#[$meta:meta])* $vis:vis struct $name:ident: $repr:ty, c_name: $c_name:literal, encoding: $encoding:literal;) => {
        $(#[$meta])*
        #[repr(transparent)]
        #[derive(Clone, Copy)]
        #[cfi_encoding = $encoding]
        $vis struct $name(/** Bindgen's underlying C integer value. */ pub $repr);
        // SAFETY: the audited table declaration supplies the C tag encoding and bindgen
        // representation; repr(transparent) preserves that integer's layout and validity.
        unsafe impl $crate::hooks::CEnum for $name {
            type Repr = $repr;
            const C_NAME: &'static str = $c_name;
        }
    };
}

/// A seq_file borrowed from the proc caller for one hook invocation.
///
/// No mutable or unguarded field access is exposed by this hook argument type.
#[repr(transparent)]
pub struct SeqFile(Opaque<bindings::seq_file>);

impl SeqFile {
    /// Borrows the live proc caller's seq_file.
    ///
    /// # Safety
    ///
    /// `ptr` is non-NULL, aligned and live for `'a` in this hook invocation.
    #[doc(hidden)]
    pub unsafe fn from_raw<'a>(ptr: *mut bindings::seq_file) -> &'a Self {
        // SAFETY: caller establishes the proc object's lifetime; Opaque is transparent.
        unsafe { &*ptr.cast() }
    }
}

/// Reports an invalid required hook argument using C WARN_ONCE, before skipping its body.
#[doc(hidden)]
pub fn warn_null(hook: &CStr) {
    // SAFETY: hook is a terminated string, used only during this synchronous warning.
    unsafe { bindings::hook_warn_null(hook.as_char_ptr()) };
}

/// Implements a table entry in the caller; bodies are outside all generated unsafe blocks.
///
/// # Safety
///
/// Only audited catalogue entries may invoke this raw declaration: the caller establishes
/// argument validity, lifetimes, aliasing and the tracepoint/probe pairing. The explicit
/// unsafe marker makes direct module use visible to the source budget check.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_native_hook {
    (unsafe; [$($meta:meta),*] $vis:vis struct $name:ident; $kind:ident $(@$permanent:ident)? $hook:ident as $id:ident;
     data: $data:ident : $data_ty:ty;
     iterator: $iterator:ident; tracepoint: $tracepoint:ident;
     raw: ($($raw:ident : $raw_ty:ty),*);
     safe: ($($arg:ident : $arg_ty:ty),*);
     valid: $valid:expr; convert: ($($convert:expr),*); body: $body:tt) => {
        $crate::__lunar_native_hook! {
            unsafe; @implementation [$($meta),*] $vis struct $name; $kind $(@$permanent)? $hook as $id;
            data: $data: $data_ty;
            iterator: $iterator; tracepoint: $tracepoint;
            raw: ($($raw: $raw_ty),*); prototype: ($($raw_ty),*);
            safe: ($($arg: $arg_ty),*);
            valid: $valid; convert: ($($convert),*); body: $body
        }
    };
    (unsafe; @implementation [$($meta:meta),*] $vis:vis struct $name:ident; $kind:ident $(@$permanent:ident)? $hook:ident as $id:ident;
     data: $data:ident : $data_ty:ty;
     iterator: $iterator:ident; tracepoint: $tracepoint:ident;
     raw: ($($raw:ident : $raw_ty:ty),*); prototype: ($($prototype:ty),*);
     safe: ($($arg:ident : $arg_ty:ty),*);
     valid: $valid:expr; convert: ($($convert:expr),*); body: $body:tt) => {
        $(#[$meta])*
        $vis struct $name;
        const _: () = {
            // A type-only assertion emits no iterator reference (T5).
            const _: unsafe extern "C" fn(*mut $crate::ffi::c_void $(, $prototype)*) -> $crate::ffi::c_int =
                $crate::bindings::$iterator;

            // Anonymous lifetimes in this ordinary function prevent the body from retaining
            // the registered data or any C argument past this invocation.
            $crate::__lunar_hook_callback! {
                callback($data: &$data_ty $(, $arg: $arg_ty)*); $body
            }

            #[export_name = concat!("lunar_hook.", stringify!($hook), ".", module_path!(), "::", stringify!($id))]
            extern "C" fn probe(raw_data: *mut $crate::ffi::c_void $(, $raw: $raw_ty)*) {
                let raw_data = $crate::__lunar_hook_probe_data!(unsafe; $kind $(@$permanent)?, $name, raw_data);
                if raw_data.is_null() || !($valid) {
                    $crate::hooks::warn_null(::kernel::c_str!(stringify!($hook)));
                    return;
                }
                // SAFETY: Registration owns the non-NULL Data; this audited table entry
                // establishes each C argument's liveness, exclusivity and callback lifetime.
                unsafe { callback(&*raw_data.cast::<$data_ty>() $(, $convert)*) };
            }
            const _: extern "C" fn(*mut $crate::ffi::c_void $(, $raw_ty)*) -> () = probe;
            // Retain a pointer-based inventory even if export_name loses its prefix.
            #[used]
            #[link_section = ".rodata..lunar_kcfi"]
            static KCFI: $crate::hooks::NamedKcfiRecord<extern "C" fn(*mut $crate::ffi::c_void $(, $raw_ty)*)> =
                $crate::hooks::NamedKcfiRecord {
                    function: probe,
                    caller: &concat!(stringify!($iterator), "\0").as_bytes()[0],
                    name: &concat!("lunar_hook.", stringify!($hook), ".", module_path!(), "::", stringify!($id), "\0").as_bytes()[0],
                };

            $crate::__lunar_native_hook_registration!(unsafe; $kind $(@$permanent)?, $name, $data_ty, $tracepoint, probe);
        };
    };
}

/// Selects callback data while restricted and permanent registrations always pass NULL to C.
///
/// # Safety
///
/// Only the audited probe generator may select this hook's permanent data slot.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_hook_probe_data {
    (unsafe; normal, $name:ident, $raw:ident) => {
        $raw
    };
    (unsafe; restricted, $name:ident, $raw:ident) => {{
        let _ = $raw;
        $name::__lunar_restricted_data().load(::core::sync::atomic::Ordering::Acquire)
    }};
    (unsafe; normal @permanent, $name:ident, $raw:ident) => {{
        let _ = $raw;
        $name::__lunar_restricted_data().load(::core::sync::atomic::Ordering::Acquire)
    }};
}

/// Registration boilerplate shared by the audited hook entries.
///
/// # Safety
///
/// The tracepoint, probe and data type must be an audited, matching catalogue declaration.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_native_hook_registration {
    (unsafe; normal, $name:ident, $data_ty:ty, $tracepoint:ident, $probe:ident) => {
        // SAFETY: the table fixes the tracepoint/probe pair, and probe borrows exactly Data.
        unsafe impl $crate::vendor_hook::VendorHook for $name {
            type Data = $data_ty;
            unsafe fn register(data: *const Self::Data) -> $crate::ffi::c_int {
                // SAFETY: caller retains Data through unregister and synchronization.
                unsafe {
                    $crate::bindings::tracepoint_probe_register(
                        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        data.cast_mut().cast(),
                    )
                }
            }
            unsafe fn unregister(data: *const Self::Data) {
                // SAFETY: caller owns this exact registration. Match the C inline unregister
                // and use the branch's own tracepoint synchronization before freeing Data.
                unsafe {
                    $crate::bindings::tracepoint_probe_unregister(
                        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        data.cast_mut().cast(),
                    );
                    $crate::bindings::tracepoint_synchronize_unregister();
                }
            }
        }
    };
    (unsafe; restricted, $name:ident, $data_ty:ty, $tracepoint:ident, $probe:ident) => {
        impl $name {
            fn __lunar_restricted_data(
            ) -> &'static ::core::sync::atomic::AtomicPtr<$crate::ffi::c_void> {
                static DATA: ::core::sync::atomic::AtomicPtr<$crate::ffi::c_void> =
                    ::core::sync::atomic::AtomicPtr::new(::core::ptr::null_mut());
                &DATA
            }
        }
        // SAFETY: the table fixes this restricted tracepoint/probe pair and Data identity.
        unsafe impl $crate::vendor_hook::RestrictedVendorHook for $name {
            type Data = $data_ty;
            unsafe fn register(data: *const Self::Data) -> $crate::ffi::c_int {
                // Publish before C enables the callback; a second registration must not
                // replace the data of an already active, irreversible registration.
                if $name::__lunar_restricted_data()
                    .compare_exchange(
                        ::core::ptr::null_mut(),
                        data.cast_mut().cast(),
                        ::core::sync::atomic::Ordering::Release,
                        ::core::sync::atomic::Ordering::Relaxed,
                    )
                    .is_err()
                {
                    return ::kernel::error::code::EBUSY.to_errno();
                }
                // SAFETY: the final-init protocol retains static Data and probe code forever.
                unsafe {
                    let ret = $crate::bindings::android_rvh_probe_register(
                        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        ::core::ptr::null_mut(),
                    );
                    if ret == 0 {
                        $crate::bindings::__module_get(crate::THIS_MODULE.as_ptr());
                        0
                    } else {
                        // Failed registration never publishes a new C probe.
                        $name::__lunar_restricted_data().store(
                            ::core::ptr::null_mut(),
                            ::core::sync::atomic::Ordering::Release,
                        );
                        // ACK rvh_func_add returns positive ENOMEM on allocation failure.
                        // Any nonzero result is failure and must not advance final init.
                        if ret > 0 {
                            -ret
                        } else {
                            ret
                        }
                    }
                }
            }
        }
        // SAFETY: this owner is the module containing probe and its static callback data.
        unsafe impl $crate::vendor_hook::FinalRestrictedHook for $name {
            fn owner() -> *mut $crate::bindings::module {
                crate::THIS_MODULE.as_ptr()
            }
        }
    };
    (unsafe; normal @permanent, $name:ident, $data_ty:ty, $tracepoint:ident, $probe:ident) => {
        impl $name {
            fn __lunar_restricted_data(
            ) -> &'static ::core::sync::atomic::AtomicPtr<$crate::ffi::c_void> {
                static DATA: ::core::sync::atomic::AtomicPtr<$crate::ffi::c_void> =
                    ::core::sync::atomic::AtomicPtr::new(::core::ptr::null_mut());
                &DATA
            }
        }
        // SAFETY: the table fixes this tracepoint/probe pair and Data identity; the slot is
        // published before C can call the probe and is never replaced or cleared.
        unsafe impl $crate::vendor_hook::PermanentHook for $name {
            type Data = $data_ty;
            unsafe fn register(data: &'static Self::Data) -> $crate::ffi::c_int {
                let data: *mut $crate::ffi::c_void = (data as *const Self::Data).cast_mut().cast();
                // Publish once per data pointer: the same pointer may register again (after an
                // unregister), another one never replaces it.
                match $name::__lunar_restricted_data().compare_exchange(
                    ::core::ptr::null_mut(),
                    data,
                    ::core::sync::atomic::Ordering::Release,
                    ::core::sync::atomic::Ordering::Relaxed,
                ) {
                    Ok(_) => {}
                    Err(current) if current == data => {}
                    Err(_) => return ::kernel::error::code::EBUSY.to_errno(),
                }
                // SAFETY: the caller's Forever token keeps the probe code; the data is static.
                unsafe {
                    $crate::bindings::tracepoint_probe_register(
                        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        ::core::ptr::null_mut(),
                    )
                }
            }
            unsafe fn unregister() {
                // SAFETY: the caller registered this pair. As C does, ignore the result and do
                // not wait for running probes: their code and data stay for good.
                let _ = unsafe {
                    $crate::bindings::tracepoint_probe_unregister(
                        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        ::core::ptr::null_mut(),
                    )
                };
            }
        }
    };
}

/// Selects an audited hook declaration; unknown hooks cannot bypass the catalogue.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_hook_table {
    (android_rvh_try_to_wake_up_success, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_try_to_wake_up_success, $($rest)*); };
    (android_rvh_cpufreq_transition, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_cpufreq_transition, $($rest)*); };
    (android_rvh_cpuset_fork, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_cpuset_fork, $($rest)*); };
    (android_vh_sched_setaffinity_early, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_vh_sched_setaffinity_early, $($rest)*); };
    (android_rvh_set_cpus_allowed_ptr, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_set_cpus_allowed_ptr, $($rest)*); };
    (android_rvh_try_to_wake_up_begin, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_try_to_wake_up_begin, $($rest)*); };
    (android_rvh_finish_prio_fork, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_finish_prio_fork, $($rest)*); };
    (android_vh_blk_mq_delay_run_hw_queue, $($rest:tt)*) => { $crate::__lunar_hook_block!(android_vh_blk_mq_delay_run_hw_queue, $($rest)*); };
    (android_vh_blk_mq_kick_requeue_list, $($rest:tt)*) => { $crate::__lunar_hook_block!(android_vh_blk_mq_kick_requeue_list, $($rest)*); };
    (android_rvh_create_worker, $($rest:tt)*) => { $crate::__lunar_hook_workqueue!(android_rvh_create_worker, $($rest)*); };
    (android_rvh_alloc_and_link_pwqs, $($rest:tt)*) => { $crate::__lunar_hook_workqueue!(android_rvh_alloc_and_link_pwqs, $($rest)*); };
    (android_vh_tune_swappiness, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_tune_swappiness, $($rest)*); };
    (android_vh_shrink_slab_bypass, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_shrink_slab_bypass, $($rest)*); };
    (android_vh_get_page_wmark, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_get_page_wmark, $($rest)*); };
    (android_vh_ra_tuning_max_page, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_ra_tuning_max_page, $($rest)*); };
    (android_vh_tune_mmap_readaround, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_tune_mmap_readaround, $($rest)*); };
    (android_vh_page_cache_ra_order_bypass, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_page_cache_ra_order_bypass, $($rest)*); };
    (android_vh_should_fault_around, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_should_fault_around, $($rest)*); };
    (android_vh_meminfo_proc_show, $($rest:tt)*) => { $crate::__lunar_hook_proc!(android_vh_meminfo_proc_show, $($rest)*); };
    (android_rvh_cpuinfo_c_show, $($rest:tt)*) => { $crate::__lunar_hook_proc!(android_rvh_cpuinfo_c_show, $($rest)*); };
    (android_vh_cgroup_attach, $($rest:tt)*) => { $crate::__lunar_hook_cgroup!(android_vh_cgroup_attach, $($rest)*); };
    (android_vh_is_fpsimd_save, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_vh_is_fpsimd_save, $($rest)*); };
    (android_rvh_sched_fork, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_sched_fork, $($rest)*); };
    (android_vh_binder_preset, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_preset, $($rest)*); };
    (android_vh_rwsem_read_wait_start, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_rwsem_read_wait_start, $($rest)*); };
    (android_vh_record_rwsem_lock_starttime, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_record_rwsem_lock_starttime, $($rest)*); };
    (android_vh_rwsem_lock_released, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_rwsem_lock_released, $($rest)*); };
    ($hook:ident, $($rest:tt)*) => { compile_error!(concat!("unknown native vendor hook `", stringify!($hook), "`: no audited hook table entry")); };
}

/// Defines a callback with the catalogue's exact, independently borrowed signature.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_hook_callback {
    ($name:ident($($arg:ident: $ty:ty),*); [$handler:path]) => {
        const _: fn($($ty),*) = $handler;
        fn $name($($arg: $ty),*) { $handler($($arg),*) }
    };
    ($name:ident($($arg:ident: $ty:ty),*); $body:block) => {
        fn $name($($arg: $ty),*) $body
    };
}

#[path = "hooks/binder.rs"]
mod binder;
#[path = "hooks/block.rs"]
mod block;
#[path = "hooks/cgroup.rs"]
mod cgroup;
#[path = "hooks/mm.rs"]
mod mm;
#[path = "hooks/proc.rs"]
mod proc;
#[path = "hooks/rwsem.rs"]
mod rwsem;
#[path = "hooks/sched.rs"]
mod sched;
#[path = "hooks/vmscan.rs"]
mod vmscan;
#[path = "hooks/workqueue.rs"]
mod workqueue;

// SPDX-License-Identifier: GPL-2.0

//! Audited, callback-local vendor hook arguments and native probe declarations.
//!
//! `#[lunar::hook(android_vh_tune_swappiness)]` on `fn handler(data: &Data, value)`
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
use core::ffi::CStr;
use kernel::{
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

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __indirect_call {
    ($({ $($route:tt)* },)*) => { $($crate::__indirect_call!(@route $($route)*);)* };
    (@route attrs: $attrs:tt, vis: [$vis:vis,], name: $name:ident, glue: [],) => {};
    (@route attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
      caller: $caller:literal, reference: $reference:literal, logical: $logical:literal,
      ty: ($ty:ty), function: ($function:path),) => {
        $($attrs)*
        const _: () = {
            #[used]
            #[link_section = ".rodata..lunar_external_indirect"]
            static RECORD: $crate::hooks::KcfiRecord<$ty> = $crate::hooks::KcfiRecord {
                function: $function, caller: &concat!($reference, "\0").as_bytes()[0],
            };
            $crate::__indirect_call!(@record ROUTE $caller $reference $logical);
        };
    };
    (@route attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
      caller: $caller:literal, reference: $reference:literal, logical: $logical:literal,) => {
        $($attrs)*
        $crate::__indirect_call!(@record $name $caller $reference $logical);
    };
    (@record $name:ident $caller:literal $reference:literal $logical:literal) => {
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
    unsafe { bindings::hook_warn_null(hook.as_ptr().cast()) };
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
    (unsafe; [$($meta:meta),*] $vis:vis struct $name:ident; $kind:ident $(@$flag:ident)* $hook:ident as $id:ident;
     data: $data:ident : $data_ty:ty;
     iterator: $iterator:ident; tracepoint: $tracepoint:tt;
     raw: ($($raw:ident : $raw_ty:ty),*);
     safe: ($($arg:ident : $arg_ty:ty),*);
     valid: $valid:expr; convert: ($($convert:expr),*); body: $body:tt) => {
        $crate::__lunar_native_hook! {
            unsafe; @implementation [$($meta),*] $vis struct $name; $kind $(@$flag)* $hook as $id;
            data: $data: $data_ty;
            iterator: $iterator; tracepoint: $tracepoint;
            raw: ($($raw: $raw_ty),*); prototype: ($($raw_ty),*);
            safe: ($($arg: $arg_ty),*);
            valid: $valid; convert: ($($convert),*); body: $body
        }
    };
    (unsafe; @implementation [$($meta:meta),*] $vis:vis struct $name:ident; $kind:ident $(@$flag:ident)* $hook:ident as $id:ident;
     data: $data:ident : $data_ty:ty;
     iterator: $iterator:ident; tracepoint: $tracepoint:tt;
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
                let raw_data = $crate::__lunar_hook_probe_data!(unsafe; $kind $(@$flag)*, $name, raw_data);
                if raw_data.is_null() || !($valid) {
                    $crate::hooks::warn_null($crate::__c_str!(stringify!($hook)));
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

            $crate::__lunar_native_hook_registration!(unsafe; $kind $(@$flag)*, $name, $data_ty, $tracepoint, probe);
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
    (unsafe; normal $(@late)?, $name:ident, $raw:ident) => {
        $raw
    };
    (unsafe; restricted, $name:ident, $raw:ident) => {{
        let _ = $raw;
        $name::__lunar_restricted_data().load(::core::sync::atomic::Ordering::Acquire)
    }};
    (unsafe; normal @permanent $(@late)?, $name:ident, $raw:ident) => {{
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
    (unsafe; normal @permanent $(@$late:ident)?, $name:ident, $data_ty:ty, $tracepoint:tt, $probe:ident) => {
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
                    $crate::__lunar_tracepoint_register!(
                        ($($late)?),
                        $tracepoint,
                        $probe,
                        ::core::ptr::null_mut(),
                    )
                }
            }
            unsafe fn unregister() {
                // SAFETY: the caller registered this pair. As C does, ignore the result and do
                // not wait for running probes: their code and data stay for good.
                let _ = unsafe {
                    $crate::bindings::tracepoint_probe_unregister(
                        $crate::__lunar_tracepoint!($tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        ::core::ptr::null_mut(),
                    )
                };
            }
        }
    };
    (unsafe; normal $(@$late:ident)?, $name:ident, $data_ty:ty, $tracepoint:tt, $probe:ident) => {
        // SAFETY: the table fixes the tracepoint/probe pair, and probe borrows exactly Data.
        unsafe impl $crate::vendor_hook::VendorHook for $name {
            type Data = $data_ty;
            unsafe fn register(data: *const Self::Data) -> $crate::ffi::c_int {
                // SAFETY: caller retains Data through unregister and synchronization.
                unsafe {
                    $crate::__lunar_tracepoint_register!(
                        ($($late)?),
                        $tracepoint,
                        $probe,
                        data.cast_mut().cast(),
                    )
                }
            }
            unsafe fn unregister(data: *const Self::Data) {
                // SAFETY: caller owns this exact registration. Match the C inline unregister
                // and use the branch's own tracepoint synchronization before freeing Data.
                unsafe {
                    $crate::bindings::tracepoint_probe_unregister(
                        $crate::__lunar_tracepoint!($tracepoint),
                        $probe as *const () as *mut $crate::ffi::c_void,
                        data.cast_mut().cast(),
                    );
                    $crate::bindings::tracepoint_synchronize_unregister();
                }
            }
        }
    };
    (unsafe; restricted, $name:ident, $data_ty:ty, $tracepoint:tt, $probe:ident) => {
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
                        $crate::__lunar_tracepoint!($tracepoint),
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
}

/// Attaches a probe at the default priority, or after the probes at the default priority
/// (`late`: C `TRACEPOINT_DEFAULT_PRIO - 1`, as `register_trace_prio_*`). Expands inside the
/// caller's unsafe block.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_tracepoint_register {
    ((), $tracepoint:tt, $probe:ident, $data:expr $(,)?) => {
        $crate::bindings::tracepoint_probe_register(
            $crate::__lunar_tracepoint!($tracepoint),
            $probe as *const () as *mut $crate::ffi::c_void,
            $data,
        )
    };
    ((late), $tracepoint:tt, $probe:ident, $data:expr $(,)?) => {
        $crate::bindings::tracepoint_probe_register_prio(
            $crate::__lunar_tracepoint!($tracepoint),
            $probe as *const () as *mut $crate::ffi::c_void,
            $data,
            $crate::bindings::TRACEPOINT_DEFAULT_PRIO as $crate::ffi::c_int - 1,
        )
    };
}

/// The address of a hook's tracepoint: `__tracepoint_<hook>` from the bindings, or for a
/// tracepoint that vmlinux defines but does not export, `(vmlinux <hook>)`, which calls the
/// getter of [`tracepoints`] in vmlinux. A module then links only lunar's export, and a getter
/// that names no tracepoint fails the build of lunar.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_tracepoint {
    ($tracepoint:ident) => {
        ::core::ptr::addr_of_mut!($crate::bindings::$tracepoint)
    };
    ((vmlinux $getter:ident)) => {
        $crate::hooks::tracepoints::$getter()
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
    (block_bio_queue, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_bio_queue, $($rest)*); };
    (block_getrq, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_getrq, $($rest)*); };
    (block_rq_insert, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_rq_insert, $($rest)*); };
    (block_rq_issue, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_rq_issue, $($rest)*); };
    (block_rq_complete, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_rq_complete, $($rest)*); };
    (block_bio_complete, $($rest:tt)*) => { $crate::__lunar_hook_block!(block_bio_complete, $($rest)*); };
    (android_vh_ufs_send_command, $($rest:tt)*) => { $crate::__lunar_hook_ufs!(android_vh_ufs_send_command, $($rest)*); };
    (android_vh_ufs_compl_command, $($rest:tt)*) => { $crate::__lunar_hook_ufs!(android_vh_ufs_compl_command, $($rest)*); };
    (android_vh_filemap_read, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_filemap_read, $($rest)*); };
    (android_vh_filemap_map_pages, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_filemap_map_pages, $($rest)*); };
    (f2fs_sync_file_enter, $($rest:tt)*) => { $crate::__lunar_hook_f2fs!(f2fs_sync_file_enter, $($rest)*); };
    (f2fs_sync_file_exit, $($rest:tt)*) => { $crate::__lunar_hook_f2fs!(f2fs_sync_file_exit, $($rest)*); };
    (f2fs_gc_begin, $($rest:tt)*) => { $crate::__lunar_hook_f2fs!(f2fs_gc_begin, $($rest)*); };
    (f2fs_gc_end, $($rest:tt)*) => { $crate::__lunar_hook_f2fs!(f2fs_gc_end, $($rest)*); };
    (f2fs_write_checkpoint, $($rest:tt)*) => { $crate::__lunar_hook_f2fs!(f2fs_write_checkpoint, $($rest)*); };
    (android_rvh_create_worker, $($rest:tt)*) => { $crate::__lunar_hook_workqueue!(android_rvh_create_worker, $($rest)*); };
    (android_rvh_alloc_and_link_pwqs, $($rest:tt)*) => { $crate::__lunar_hook_workqueue!(android_rvh_alloc_and_link_pwqs, $($rest)*); };
    (android_vh_tune_swappiness, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_tune_swappiness, $($rest)*); };
    (android_vh_shrink_slab_bypass, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_shrink_slab_bypass, $($rest)*); };
    (android_vh_get_page_wmark, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_get_page_wmark, $($rest)*); };
    (android_vh_ra_tuning_max_page, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_ra_tuning_max_page, $($rest)*); };
    (android_vh_tune_mmap_readaround, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_tune_mmap_readaround, $($rest)*); };
    (android_vh_page_cache_ra_order_bypass, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_page_cache_ra_order_bypass, $($rest)*); };
    (android_vh_should_fault_around, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_should_fault_around, $($rest)*); };
    (android_vh_mem_cgroup_css_offline, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_mem_cgroup_css_offline, $($rest)*); };
    (android_vh_mem_cgroup_alloc, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_mem_cgroup_alloc, $($rest)*); };
    (android_vh_mem_cgroup_free, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_mem_cgroup_free, $($rest)*); };
    (android_vh_mem_cgroup_css_online, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_mem_cgroup_css_online, $($rest)*); };
    (android_vh_mem_cgroup_charge, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_mem_cgroup_charge, $($rest)*); };
    (android_vh_filemap_add_folio, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_vh_filemap_add_folio, $($rest)*); };
    (android_rvh_swap_read_folio_bdev_sync, $($rest:tt)*) => { $crate::__lunar_hook_mm!(android_rvh_swap_read_folio_bdev_sync, $($rest)*); };
    (lunar_rvh_swap_write_direct, $($rest:tt)*) => { $crate::__lunar_hook_mm!(lunar_rvh_swap_write_direct, $($rest)*); };
    (android_vh_tune_scan_type, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_tune_scan_type, $($rest)*); };
    (android_vh_shrink_node, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_shrink_node, $($rest)*); };
    (android_vh_shrink_node_memcgs, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_shrink_node_memcgs, $($rest)*); };
    (android_vh_should_memcg_bypass, $($rest:tt)*) => { $crate::__lunar_hook_vmscan!(android_vh_should_memcg_bypass, $($rest)*); };
    (android_vh_meminfo_proc_show, $($rest:tt)*) => { $crate::__lunar_hook_proc!(android_vh_meminfo_proc_show, $($rest)*); };
    (android_rvh_cpuinfo_c_show, $($rest:tt)*) => { $crate::__lunar_hook_proc!(android_rvh_cpuinfo_c_show, $($rest)*); };
    (android_vh_cgroup_attach, $($rest:tt)*) => { $crate::__lunar_hook_cgroup!(android_vh_cgroup_attach, $($rest)*); };
    (android_vh_is_fpsimd_save, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_vh_is_fpsimd_save, $($rest)*); };
    (android_rvh_sched_fork, $($rest:tt)*) => { $crate::__lunar_hook_sched!(android_rvh_sched_fork, $($rest)*); };
    (android_vh_binder_preset, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_preset, $($rest)*); };
    (android_vh_binder_transaction_init, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_transaction_init, $($rest)*); };
    (android_vh_binder_set_priority, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_set_priority, $($rest)*); };
    (android_vh_binder_trans, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_trans, $($rest)*); };
    (android_vh_binder_proc_transaction, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_proc_transaction, $($rest)*); };
    (android_vh_binder_proc_transaction_finish, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_proc_transaction_finish, $($rest)*); };
    (android_vh_binder_wait_for_work, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_wait_for_work, $($rest)*); };
    (android_vh_binder_alloc_new_buf_locked, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_alloc_new_buf_locked, $($rest)*); };
    (android_vh_binder_reply, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_reply, $($rest)*); };
    (android_vh_binder_restore_priority, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_restore_priority, $($rest)*); };
    (android_vh_free_oem_binder_struct, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_free_oem_binder_struct, $($rest)*); };
    (android_vh_binder_buffer_release, $($rest:tt)*) => { $crate::__lunar_hook_binder!(android_vh_binder_buffer_release, $($rest)*); };
    (android_vh_rwsem_read_wait_start, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_rwsem_read_wait_start, $($rest)*); };
    (android_vh_record_rwsem_lock_starttime, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_record_rwsem_lock_starttime, $($rest)*); };
    (android_vh_rwsem_lock_released, $($rest:tt)*) => { $crate::__lunar_hook_rwsem!(android_vh_rwsem_lock_released, $($rest)*); };
    (cpu_frequency, $($rest:tt)*) => { $crate::__lunar_hook_power!(cpu_frequency, $($rest)*); };
    (cpu_frequency_limits, $($rest:tt)*) => { $crate::__lunar_hook_power!(cpu_frequency_limits, $($rest)*); };
    (sched_switch, $($rest:tt)*) => { $crate::__lunar_hook_sched!(sched_switch, $($rest)*); };
    (android_rvh___set_task_cpu, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh___set_task_cpu, $($rest)*); };
    (android_rvh_set_task_cpu, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_set_task_cpu, $($rest)*); };
    (android_rvh_account_irq, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_account_irq, $($rest)*); };
    (android_rvh_cpu_cgroup_attach, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_cpu_cgroup_attach, $($rest)*); };
    (android_rvh_cpu_cgroup_online, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_cpu_cgroup_online, $($rest)*); };
    (android_vh_cpu_cgroup_css_free, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_vh_cpu_cgroup_css_free, $($rest)*); };
    (android_rvh_dequeue_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_dequeue_task, $($rest)*); };
    (android_rvh_enqueue_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_enqueue_task, $($rest)*); };
    (android_rvh_do_sched_yield, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_do_sched_yield, $($rest)*); };
    (android_rvh_flush_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_flush_task, $($rest)*); };
    (android_rvh_new_task_stats, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_new_task_stats, $($rest)*); };
    (android_rvh_sched_cpu_dying, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_sched_cpu_dying, $($rest)*); };
    (android_rvh_sched_cpu_starting, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_sched_cpu_starting, $($rest)*); };
    (android_rvh_sched_exec, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_sched_exec, $($rest)*); };
    (android_rvh_sched_fork_init, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_sched_fork_init, $($rest)*); };
    (android_rvh_schedule, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_schedule, $($rest)*); };
    (android_rvh_tick_entry, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_tick_entry, $($rest)*); };
    (android_rvh_try_to_wake_up, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_try_to_wake_up, $($rest)*); };
    (android_rvh_ttwu_cond, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_ttwu_cond, $($rest)*); };
    (android_rvh_wake_up_new_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_wake_up_new_task, $($rest)*); };
    (android_vh_dup_task_struct, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_vh_dup_task_struct, $($rest)*); };
    (android_vh_scheduler_tick, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_vh_scheduler_tick, $($rest)*); };
    (android_vh_scx_ops_enable_state, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_vh_scx_ops_enable_state, $($rest)*); };
    (android_rvh_schedule_bug, $($rest:tt)*) => { $crate::__lunar_hook_sched_core!(android_rvh_schedule_bug, $($rest)*); };
    (android_rvh_update_cpu_capacity, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_update_cpu_capacity, $($rest)*); };
    (android_rvh_update_misfit_status, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_update_misfit_status, $($rest)*); };
    (android_rvh_can_migrate_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_can_migrate_task, $($rest)*); };
    (android_rvh_check_preempt_wakeup_fair, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_check_preempt_wakeup_fair, $($rest)*); };
    (android_rvh_find_busiest_queue, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_find_busiest_queue, $($rest)*); };
    (android_rvh_find_new_ilb, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_find_new_ilb, $($rest)*); };
    (android_rvh_replace_next_task_fair, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_replace_next_task_fair, $($rest)*); };
    (android_rvh_sched_newidle_balance, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_sched_newidle_balance, $($rest)*); };
    (android_rvh_sched_nohz_balancer_kick, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_sched_nohz_balancer_kick, $($rest)*); };
    (android_rvh_select_task_rq_fair, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(android_rvh_select_task_rq_fair, $($rest)*); };
    (sched_overutilized_tp, $($rest:tt)*) => { $crate::__lunar_hook_sched_fair!(sched_overutilized_tp, $($rest)*); };
    (android_rvh_find_lowest_rq, $($rest:tt)*) => { $crate::__lunar_hook_sched_rt!(android_rvh_find_lowest_rq, $($rest)*); };
    (android_rvh_rto_next_cpu, $($rest:tt)*) => { $crate::__lunar_hook_sched_rt!(android_rvh_rto_next_cpu, $($rest)*); };
    (android_rvh_select_task_rq_rt, $($rest:tt)*) => { $crate::__lunar_hook_sched_rt!(android_rvh_select_task_rq_rt, $($rest)*); };
    (android_rvh_build_perf_domains, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_rvh_build_perf_domains, $($rest)*); };
    (android_rvh_update_thermal_stats, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_rvh_update_thermal_stats, $($rest)*); };
    (android_vh_update_topology_flags_workfn, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_vh_update_topology_flags_workfn, $($rest)*); };
    (android_rvh_get_nohz_timer_target, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_rvh_get_nohz_timer_target, $($rest)*); };
    (android_rvh_is_cpu_allowed, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_rvh_is_cpu_allowed, $($rest)*); };
    (android_rvh_set_cpus_allowed_by_task, $($rest:tt)*) => { $crate::__lunar_hook_sched_topology!(android_rvh_set_cpus_allowed_by_task, $($rest)*); };
    (android_rvh_preempt_disable, $($rest:tt)*) => { $crate::__lunar_hook_preempt!(android_rvh_preempt_disable, $($rest)*); };
    (android_rvh_preempt_enable, $($rest:tt)*) => { $crate::__lunar_hook_preempt!(android_rvh_preempt_enable, $($rest)*); };
    (android_rvh_irqs_disable, $($rest:tt)*) => { $crate::__lunar_hook_preempt!(android_rvh_irqs_disable, $($rest)*); };
    (android_rvh_irqs_enable, $($rest:tt)*) => { $crate::__lunar_hook_preempt!(android_rvh_irqs_enable, $($rest)*); };
    (android_vh_cpu_idle_enter, $($rest:tt)*) => { $crate::__lunar_hook_cpuidle!(android_vh_cpu_idle_enter, $($rest)*); };
    (android_vh_cpu_idle_exit, $($rest:tt)*) => { $crate::__lunar_hook_cpuidle!(android_vh_cpu_idle_exit, $($rest)*); };
    (android_vh_freq_qos_add_request, $($rest:tt)*) => { $crate::__lunar_hook_qos!(android_vh_freq_qos_add_request, $($rest)*); };
    (android_vh_freq_qos_update_request, $($rest:tt)*) => { $crate::__lunar_hook_qos!(android_vh_freq_qos_update_request, $($rest)*); };
    (android_vh_freq_qos_remove_request, $($rest:tt)*) => { $crate::__lunar_hook_qos!(android_vh_freq_qos_remove_request, $($rest)*); };
    (android_vh_alter_mutex_list_add, $($rest:tt)*) => { $crate::__lunar_hook_mutex!(android_vh_alter_mutex_list_add, $($rest)*); };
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
#[path = "hooks/cpuidle.rs"]
mod cpuidle;
#[path = "hooks/f2fs.rs"]
pub mod f2fs;
#[path = "hooks/mm.rs"]
mod mm;
#[path = "hooks/mutex.rs"]
mod mutex;
#[path = "hooks/power.rs"]
mod power;
#[path = "hooks/preempt.rs"]
mod preempt;
#[path = "hooks/proc.rs"]
mod proc;
#[path = "hooks/qos.rs"]
mod qos;
#[path = "hooks/rwsem.rs"]
mod rwsem;
#[path = "hooks/sched.rs"]
mod sched;
#[path = "hooks/sched_core.rs"]
mod sched_core;
#[path = "hooks/sched_fair.rs"]
mod sched_fair;
#[path = "hooks/sched_rt.rs"]
mod sched_rt;
#[path = "hooks/sched_topology.rs"]
mod sched_topology;
#[path = "hooks/tracepoints.rs"]
pub mod tracepoints;
#[path = "hooks/ufs.rs"]
mod ufs;
#[path = "hooks/vmscan.rs"]
mod vmscan;
#[path = "hooks/workqueue.rs"]
mod workqueue;

pub use qos::FreqQosType;

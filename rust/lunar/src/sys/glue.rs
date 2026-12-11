// SPDX-License-Identifier: GPL-2.0

//! Declarations that the build tool reads to generate a feature's object glue.
//!
//! A feature with object glue (`glue` in its build.toml) does not list the glue entries: the
//! tool derives them from the Rust sources of each object and from the feature's C headers. A
//! `#[no_mangle]` definition declared in a feature header becomes data or a native function,
//! `c_header` [`#[lunar::export]`](crate::export) and `abi`/`bridge`
//! [`#[lunar::hook]`](crate::hook) bridges become exports and hooks,
//! [`#[lunar::c_fn]`](crate::c_fn) names a C trampoline to a Rust function, and the macros here
//! name what a Rust definition cannot express. They generate no code, except the typed handle of
//! [`atomic_notifier_head!`](crate::atomic_notifier_head) (the hidden backend of
//! `#[lunar::c_fn]` only writes the function out); the tool reads each invocation as written, so
//! call them by their path, `lunar::static_srcu!` and so on, never through a `use`.

/// The backend of [`#[lunar::c_fn]`](crate::c_fn): the function, `#[no_mangle] extern "C"`.
///
/// The attribute passes the function's `unsafe`, if any, in brackets first. This macro allows
/// unsafe code, so the attribute that the C name needs does not trip `unsafe_code` in a crate
/// that denies or forbids it. Unsafe code in the body is still checked, and the attribute
/// repeats an `unsafe fn` at the caller's span so that its declaration is checked too.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __c_fn {
    (
        [$($unsafety:tt)?]
        $(#[$meta:meta])*
        $vis:vis fn $name:ident $params:tt $(-> $ret:ty)? $body:block
    ) => {
        #[no_mangle]
        $(#[$meta])*
        $vis $($unsafety)? extern "C" fn $name $params $(-> $ret)? $body

        const _: *const () = $name as *const ();
    };
}

/// Names an SRCU domain that the generated glue defines with `DEFINE_SRCU(name)`.
///
/// Declare the domain in the feature's bindgen header to refer to it from Rust.
#[macro_export]
macro_rules! static_srcu {
    ($name:ident $(,)?) => {};
}

/// Names a per-CPU `spinlock_t` that the generated glue defines, initialised unlocked.
#[macro_export]
macro_rules! percpu_spinlock {
    ($name:ident $(,)?) => {};
}

/// Names a per-CPU `rwlock_t` that the generated glue defines.
#[macro_export]
macro_rules! percpu_rwlock {
    ($name:ident $(,)?) => {};
}

/// Names an atomic notifier chain head that the generated glue defines with
/// `ATOMIC_NOTIFIER_HEAD(name)`, and declares its typed handle.
///
/// The handle is a `static` of the same name, a [`notifier::AtomicHead<Data>`]: call the chain
/// and register listeners through it. `Data` is the type of the data of every call: Rust calls
/// pass `&mut Data` and listeners receive it. C code of the feature reaches the chain through
/// an `extern` declaration in a header, as before, and must pass the address of a `Data` too,
/// which nothing else reads or writes until the call returns (no other call of the chain gets
/// the same `Data` meanwhile). A C listener must not keep the address after it returns.
///
/// ```ignore
/// // C: ATOMIC_NOTIFIER_HEAD(demo_chain);
/// //    atomic_notifier_call_chain(&demo_chain, 0, &data); /* struct demo_data data */
/// lunar::atomic_notifier_head!(demo_chain: c::demo_data);
///
/// demo_chain.call(0, &mut data)?;
/// ```
///
/// [`notifier::AtomicHead`]: crate::notifier::AtomicHead
#[macro_export]
#[allow_internal_unsafe]
macro_rules! atomic_notifier_head {
    ($name:ident: $data:ty $(,)?) => {
        /// The atomic notifier chain that the object glue defines under this name.
        #[allow(
            non_upper_case_globals,
            reason = "the handle has the C name of the chain, which the callers of the macro choose"
        )]
        static $name: $crate::notifier::AtomicHead<$data> = {
            extern "C" {
                static mut $name: $crate::bindings::atomic_notifier_head;
            }
            // `addr_of!` cast to `*mut`: rustc before 1.83 (the 6.12 toolchain) refuses
            // `addr_of_mut!` in a static. No reference is made, so C may write the chain.
            // SAFETY: the glue defines the chain with ATOMIC_NOTIFIER_HEAD() in this object,
            // statically initialized and never freed. Rust calls pass a `$data` through the
            // handle; the feature's C callers pass one as the declaration states.
            unsafe {
                $crate::notifier::AtomicHead::from_raw(::core::ptr::addr_of!($name).cast_mut())
            }
        };
    };
}

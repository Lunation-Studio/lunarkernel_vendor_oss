// SPDX-License-Identifier: GPL-2.0

//! Module declarations, the final, irreversible restricted-hook registration phase, and
//! modules that can never be unloaded.

use kernel::prelude::*;

/// Declares a kernel module on both supported branches.
///
/// A module without state needs only a name, a description and the code to run at load time;
/// the author defaults to `LunarKernel Developers` and the license to `GPL`:
///
/// ```ignore
/// lunar::module! {
///     name: "foo",
///     description: "Foo",
///     init: || {
///         pr_info!("loaded\n");
///         Ok(())
///     },
/// }
/// ```
///
/// A module with state names its type, which implements [`Module`](crate::Module); leave out
/// both `authors` and `license` for the same defaults, or write both:
///
/// ```ignore
/// lunar::module! {
///     type: Foo,
///     name: "foo",
///     description: "Foo",
/// }
/// ```
///
/// The optional final keys `restricted_hooks: [Hook => &DATA, ...],
/// restricted_failure: disable,` require the module type to implement
/// [`RestrictedModule`](crate::vendor_hook::RestrictedModule). All ordinary init
/// and data-expression evaluation completes before registration starts. When
/// [`RestrictedModule::active`](crate::vendor_hook::RestrictedModule::active) returns false
/// after init, nothing registers and nothing pins the module. A first
/// registration failure fails init; after one success the module stays pinned,
/// later failures log, call `disable`, and return success while retaining resources.
/// The macro never relaxes the caller's unsafe-code lint.
///
/// A type form may end with `modinfo: [key = "value", ...]` for extra `.modinfo` lines
/// (C `MODULE_INFO`/`MODULE_SOFTDEP`). The keys are `softdep` and `built_with`; a loadable
/// module gets `key=value`, a built-in one `<name>.key=value`:
///
/// ```ignore
/// lunar::module! {
///     type: Policy,
///     name: "mpam_policy",
///     description: "MPAM policy",
///     restricted_hooks: [Fork => &()],
///     restricted_failure: disable,
///     modinfo: [softdep = "pre: mpam_arch"],
/// }
/// ```
///
/// `permanent: true` (type form only, after `license`, or after `description` with the default
/// author and license) declares a module that can never be unloaded, as a C module without
/// `module_exit`: there is no `cleanup_module`, so `rmmod` fails with `EBUSY` and
/// `/proc/modules` shows `[permanent]`. The type implements
/// [`PermanentModule`](crate::module::PermanentModule), whose `init` receives the
/// [`Forever`](crate::module::Forever) token; the state it returns is never dropped. The
/// optional keys `alias: [..]` and `firmware: [..]` go between `license` and `permanent`:
///
/// ```ignore
/// lunar::module! {
///     type: Qs,
///     name: "os_cpu_qs",
///     authors: ["LunarKernel Developers"],
///     description: "OS-CPU QOS sched Driver",
///     license: "GPL v2",
///     permanent: true,
///     modinfo: [built_with = "DDK"],
/// }
/// ```
#[macro_export]
#[allow_internal_unsafe]
macro_rules! module {
    (type: $type:tt, name: $name:tt, authors: [$($author:tt),* $(,)?],
     description: $description:tt, license: $license:tt,
     restricted_hooks: [$($hook:ty => $data:expr),+ $(,)?],
     restricted_failure: disable
     $(, modinfo: [$($key:ident = $value:literal),* $(,)?])? $(,)?) => {
        struct __LunarFinalModule { _inner: $type }
        impl ::kernel::Module for __LunarFinalModule {
            fn init(module: &'static ::kernel::ThisModule) -> ::kernel::prelude::Result<Self> {
                let mut inner = <$type as ::kernel::Module>::init(module)?;
                if !<$type as $crate::vendor_hook::RestrictedModule>::active(&inner) {
                    return Ok(Self { _inner: inner });
                }
                // Evaluate every caller expression while init may still fail or return.
                let hooks = [$($crate::vendor_hook::FinalHook::new::<$hook>($data)),+];
                let mut pinned = false;
                let mut complete = true;
                for hook in &hooks {
                    // SAFETY: resource preparation is complete. After the first success this
                    // function retains inner on every later registration/configuration failure.
                    match unsafe { hook.register(module) } {
                        Ok(()) => pinned = true,
                        Err(error) if !pinned => return Err(error),
                        Err(error) => {
                            ::kernel::pr_err!("restricted hook failed after module pin: {}; disabling functionality\n", error.to_errno());
                            <$type as $crate::vendor_hook::RestrictedModule>::disable(&mut inner);
                            complete = false;
                            break;
                        }
                    }
                }
                if complete {
                    if let Err(error) = <$type as $crate::vendor_hook::RestrictedModule>::after_restricted(&mut inner) {
                        ::kernel::pr_err!("restricted hook configuration failed after module pin: {}; disabling functionality\n", error.to_errno());
                        <$type as $crate::vendor_hook::RestrictedModule>::disable(&mut inner);
                    }
                }
                Ok(Self { _inner: inner })
            }
        }
        $crate::__lunar_module_native! {
            type: __LunarFinalModule, name: $name, authors: [$($author),*],
            description: $description, license: $license,
        }
        $($crate::__lunar_modinfo_keys! { $($key = $value),* })?
    };
    // The project's defaults for the author and the license, with restricted hooks.
    (type: $type:tt, name: $name:tt, description: $description:tt,
     restricted_hooks: [$($hook:ty => $data:expr),+ $(,)?],
     restricted_failure: disable
     $(, modinfo: [$($key:ident = $value:literal),* $(,)?])? $(,)?) => {
        $crate::module! {
            type: $type, name: $name, authors: ["LunarKernel Developers"],
            description: $description, license: "GPL",
            restricted_hooks: [$($hook => $data),+],
            restricted_failure: disable
            $(, modinfo: [$($key = $value),*])?
        }
    };
    // A module that can never be unloaded.
    (type: $type:tt, name: $name:literal, authors: [$($author:literal),* $(,)?],
     description: $description:literal, license: $license:literal,
     $(alias: [$($alias:literal),* $(,)?],)? $(firmware: [$($firmware:literal),* $(,)?],)?
     permanent: true $(, modinfo: [$($key:ident = $value:literal),* $(,)?])? $(,)?) => {
        $crate::__lunar_permanent_module! {
            type: $type, name: $name,
            records: [
                $(concat!("author=", $author),)*
                concat!("description=", $description),
                concat!("license=", $license),
                $($(concat!("alias=", $alias),)*)?
                $($(concat!("firmware=", $firmware),)*)?
            ],
        }
        $($crate::__lunar_modinfo_keys! { $($key = $value),* })?
    };
    (type: $type:tt, name: $name:literal, description: $description:literal,
     permanent: true $(, modinfo: [$($key:ident = $value:literal),* $(,)?])? $(,)?) => {
        $crate::module! {
            type: $type, name: $name, authors: ["LunarKernel Developers"],
            description: $description, license: "GPL", permanent: true
            $(, modinfo: [$($key = $value),*])?
        }
    };
    // Extra modinfo lines for a module with state.
    (type: $type:tt, name: $name:tt, authors: [$($author:tt),* $(,)?],
     description: $description:tt, license: $license:tt,
     modinfo: [$($key:ident = $value:literal),* $(,)?] $(,)?) => {
        $crate::__lunar_module_native! {
            type: $type, name: $name, authors: [$($author),*],
            description: $description, license: $license,
        }
        $crate::__lunar_modinfo_keys! { $($key = $value),* }
    };
    (type: $type:tt, name: $name:tt, description: $description:tt,
     modinfo: [$($key:ident = $value:literal),* $(,)?] $(,)?) => {
        $crate::module! {
            type: $type, name: $name, authors: ["LunarKernel Developers"],
            description: $description, license: "GPL",
            modinfo: [$($key = $value),*],
        }
    };
    // A module without state: `init` runs at load time and nothing runs at unload.
    (name: $name:tt, description: $description:tt, init: $init:expr $(,)?) => {
        $crate::module! {
            name: $name, authors: ["LunarKernel Developers"], description: $description,
            license: "GPL", init: $init,
        }
    };
    (name: $name:tt, authors: [$($author:tt),* $(,)?], description: $description:tt,
     license: $license:tt, init: $init:expr $(,)?) => {
        struct __LunarInitModule;
        impl $crate::Module for __LunarInitModule {
            fn init(_module: &'static $crate::ThisModule) -> $crate::error::Result<Self> {
                let init: fn() -> $crate::error::Result = $init;
                init()?;
                Ok(Self)
            }
        }
        $crate::__lunar_module_native! {
            type: __LunarInitModule, name: $name, authors: [$($author),*],
            description: $description, license: $license,
        }
    };
    // The project's defaults for the author and the license.
    (type: $type:tt, name: $name:tt, description: $description:tt $(,)?) => {
        $crate::module! {
            type: $type, name: $name, authors: ["LunarKernel Developers"],
            description: $description, license: "GPL",
        }
    };
    ($($fields:tt)*) => { $crate::__lunar_module_native! { $($fields)* } };
}

/// Checks the keys of `module!`'s `modinfo: [..]` and emits their lines.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_modinfo_keys {
    ($($key:ident = $value:literal),* $(,)?) => {
        $(
            $crate::__lunar_modinfo_key!($key);
            $crate::__lunar_modinfo!(concat!(stringify!($key), "=", $value));
        )*
    };
}

/// Accepts the `modinfo: [..]` keys that features may set.
#[doc(hidden)]
#[macro_export]
macro_rules! __lunar_modinfo_key {
    (softdep) => {};
    (built_with) => {};
    ($key:ident) => {
        compile_error!(concat!(
            "unknown module! modinfo key `",
            stringify!($key),
            "`: the keys are softdep and built_with"
        ));
    };
}

/// Emits `.modinfo` lines: `key=value` in a loadable module, `<name>.key=value` built in.
///
/// The invoking crate root must define `__LOG_PREFIX` (the module name with a NUL), as the
/// kernel's `module!` and the permanent skeleton do.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_modinfo {
    ($($record:expr),* $(,)?) => {
        $(
            const _: () = {
                #[used(compiler)]
                #[link_section = ".modinfo"]
                static INFO: [u8; $crate::module_param::name_len(
                    crate::__LOG_PREFIX,
                    $record,
                    !cfg!(MODULE),
                )] = $crate::module_param::name_bytes(crate::__LOG_PREFIX, $record, !cfg!(MODULE));
            };
        )*
    };
}

/// The skeleton of a `permanent: true` module.
///
/// It emits what the kernel's `module!` emits, except `cleanup_module`, its addressable static
/// and the built-in exit function: `__LOG_PREFIX`, `THIS_MODULE`, the module metadata of the
/// branch, `__IS_RUST_MODULE`, `init_module` in `.init.text` with its addressable static, the
/// built-in init function with its `.initcall6.init` entry, and the `.modinfo` lines (with the
/// built-in `file=`). The state lives in a static that is never dropped.
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __lunar_permanent_module {
    (type: $type:tt, name: $name:literal, records: [$($record:expr,)*],) => {
        /// The module name with a NUL, read by the printing macros and the module parameters.
        const __LOG_PREFIX: &[u8] = concat!($name, "\0").as_bytes();

        const _: () = assert!(
            $crate::module::__plain_name(__LOG_PREFIX),
            "a permanent module name has only letters, digits and underscores"
        );

        #[cfg(MODULE)]
        // SAFETY: the loader constructs `__this_module` and frees it only with the module.
        static THIS_MODULE: ::kernel::ThisModule = unsafe {
            extern "C" {
                static __this_module: ::kernel::types::Opaque<::kernel::bindings::module>;
            }

            ::kernel::ThisModule::from_ptr(__this_module.get())
        };
        #[cfg(not(MODULE))]
        static THIS_MODULE: ::kernel::ThisModule = {
            // SAFETY: built-in code has no module object.
            unsafe { ::kernel::ThisModule::from_ptr(::core::ptr::null_mut()) }
        };

        $crate::__lunar_module_metadata!($type, $name);

        $crate::__lunar_modinfo!($($record),*);
        #[cfg(not(MODULE))]
        $crate::__lunar_modinfo!(concat!("file=", env!("RUST_MODFILE")));

        const _: () = {
            /// The "Rust loadable module" mark.
            #[cfg(MODULE)]
            #[doc(hidden)]
            #[used(compiler)]
            static __IS_RUST_MODULE: () = ();

            static mut __MOD: ::core::mem::MaybeUninit<$type> = ::core::mem::MaybeUninit::uninit();

            /// Runs the module's init once and keeps its state for good.
            fn __init() -> $crate::ffi::c_int {
                // SAFETY: this is the init of a module without cleanup_module whose state is
                // never dropped, the condition of the token.
                let forever = unsafe { $crate::module::Forever::__new() };
                match <$type as $crate::module::PermanentModule>::init(&THIS_MODULE, forever) {
                    Ok(module) => {
                        // SAFETY: only this function touches __MOD, and the kernel calls it once
                        // (init_module or the initcall).
                        unsafe {
                            ::core::ptr::addr_of_mut!(__MOD)
                                .write(::core::mem::MaybeUninit::new(module))
                        };
                        0
                    }
                    Err(error) => error.to_errno(),
                }
            }

            // Loadable modules export `init_module`; without `cleanup_module` they never unload.
            #[cfg(MODULE)]
            #[doc(hidden)]
            #[no_mangle]
            #[link_section = ".init.text"]
            pub extern "C" fn init_module() -> $crate::ffi::c_int {
                __init()
            }

            #[cfg(MODULE)]
            #[doc(hidden)]
            #[used(compiler)]
            #[link_section = ".init.data"]
            static __UNIQUE_ID___addressable_init_module: extern "C" fn() -> i32 = init_module;

            // Built-in modules are initialized through an initcall entry, with a unique name.
            #[cfg(not(MODULE))]
            #[doc(hidden)]
            #[export_name = concat!("__", $name, "_init")]
            pub extern "C" fn __lunar_builtin_init() -> $crate::ffi::c_int {
                __init()
            }

            #[cfg(not(MODULE))]
            #[cfg(not(CONFIG_HAVE_ARCH_PREL32_RELOCATIONS))]
            #[doc(hidden)]
            #[used(compiler)]
            #[link_section = ".initcall6.init"]
            static __INITCALL: extern "C" fn() -> $crate::ffi::c_int = __lunar_builtin_init;
        };

        // The relative initcall entry for `__<name>_init`, outside the block above because
        // `global_asm!` cannot be a statement.
        #[cfg(not(MODULE))]
        #[cfg(CONFIG_HAVE_ARCH_PREL32_RELOCATIONS)]
        ::core::arch::global_asm!(concat!(
            ".section \".initcall6.init\", \"a\"\n__",
            $name,
            "_initcall:\n    .long   __",
            $name,
            "_init - .\n    .previous\n"
        ));
    };
}

/// Whether a NUL-terminated module name has only ASCII letters, digits and underscores, so that
/// its built-in symbols and `.modinfo` prefix match `KBUILD_MODNAME`.
#[doc(hidden)]
pub const fn __plain_name(name: &[u8]) -> bool {
    let mut at = 0;
    while at + 1 < name.len() {
        if !(name[at].is_ascii_alphanumeric() || name[at] == b'_') {
            return false;
        }
        at += 1;
    }
    name.len() > 1
}

/// Takes a reference on the module (C `__module_get(THIS_MODULE)`), so that it can no longer be
/// unloaded.
///
/// Does nothing for built-in code, whose module pointer is NULL. There is no unpin: call this
/// when the module hands out something that must outlive any unload.
pub fn pin(module: &'static crate::ThisModule) {
    // SAFETY: a ThisModule token names this live module or NULL, which __module_get ignores.
    unsafe { crate::bindings::__module_get(module.as_ptr()) }
}

/// A module that can never be unloaded: the type of `lunar::module!` with `permanent: true`.
///
/// The kernel calls [`PermanentModule::init`] once. A failed init unloads the module as usual;
/// after a successful one the module has no `cleanup_module` and its state is never dropped.
pub trait PermanentModule: Sized + Sync + Send {
    /// Initializes the module with its token and the [`Forever`] proof.
    fn init(module: &'static crate::ThisModule, forever: Forever) -> Result<Self>;
}

/// Proof that the running code belongs to a permanent module.
///
/// Only the skeleton of `lunar::module!` with `permanent: true` makes one and hands it to
/// [`PermanentModule::init`]. While the token exists, the module's text and static data are
/// freed only after a failed init, which first waits for an RCU grace period (r66
/// kernel/module/main.c:3174, r73 :3090), and never after a successful one.
#[derive(Clone, Copy)]
pub struct Forever(());

impl Forever {
    /// Use `lunar::module!` with `permanent: true`.
    ///
    /// # Safety
    ///
    /// Only the init of a module without `cleanup_module`, whose state is never dropped, may
    /// make the token.
    #[doc(hidden)]
    pub const unsafe fn __new() -> Self {
        Self(())
    }
}

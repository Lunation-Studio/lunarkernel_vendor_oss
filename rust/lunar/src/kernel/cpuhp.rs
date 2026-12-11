// SPDX-License-Identifier: GPL-2.0

//! CPU hotplug states: callbacks that run as each CPU comes online and goes offline.
//!
//! [`cpuhp!`](crate::cpuhp) declares a dynamic state (C `CPUHP_AP_ONLINE_DYN`) with its
//! callbacks; `STATE.register()?` installs it and returns the [`Registration`] that removes it
//! on drop:
//!
//! ```ignore
//! lunar::cpuhp! {
//!     TP {
//!         name: c"walt/tp:online",
//!         online: tp_online,
//!         offline: tp_offline,
//!     },
//! }
//!
//! fn tp_online(cpu: u32) -> Result {
//!     reset(cpu);
//!     Ok(())
//! }
//!
//! fn tp_offline(cpu: u32) {
//!     flush(cpu);
//! }
//!
//! let registration = TP.register()?;
//! ```
//!
//! The matching C:
//!
//! ```c
//! static int tp_online(unsigned int cpu) { reset(cpu); return 0; }
//! static int tp_offline(unsigned int cpu) { flush(cpu); return 0; }
//!
//! state = cpuhp_setup_state(CPUHP_AP_ONLINE_DYN, "walt/tp:online", tp_online, tp_offline);
//! if (state < 0)
//!         return state;
//! ...
//! cpuhp_remove_state(state);
//! ```
//!
//! `register` runs `online` on every CPU that is already online, and dropping the registration
//! runs `offline` on every online CPU, as `cpuhp_setup_state()` and `cpuhp_remove_state()` do.
//! `nocalls: true` installs and removes the state without these calls
//! (`cpuhp_setup_state_nocalls()`, `cpuhp_remove_state_nocalls()`).
//!
//! The callbacks take the CPU number and run in process context, in the hotplug thread of that
//! CPU (`cpuhp/N`), while the CPU hotplug lock is held: for writing when the CPU comes up or
//! goes down, for reading (by the registering task) when `register` or the drop runs them. They
//! may sleep, but must not register or drop a state, call
//! [`cpu::stop_machine`](crate::cpu::stop_machine) or wait for anything that takes the hotplug
//! lock. An error from `online` fails bringing the CPU up (and `register`, which then runs
//! `offline` on the CPUs that succeeded). `offline` returns nothing: the kernel treats a failed
//! teardown as a bug (`BUG_ON()`), so it must always finish.

use crate::{
    bindings,
    ffi::{
        c_int,
        c_uint, //
    },
    task, //
};
use core::ffi::CStr;
use kernel::{
    error::to_result,
    prelude::*, //
};

/// A callback of a hotplug state, as `cpuhp!` generates it.
type Callback = extern "C" fn(c_uint) -> c_int;

/// A CPU hotplug state declared by [`cpuhp!`](crate::cpuhp).
pub struct State {
    name: &'static CStr,
    online: Option<Callback>,
    offline: Option<Callback>,
    invoke: bool,
}

impl State {
    /// Use [`cpuhp!`](crate::cpuhp).
    ///
    /// # Safety
    /// `offline` returns 0 for every CPU: `cpuhp_issue_call()` calls `BUG()` when a teardown
    /// callback fails.
    #[doc(hidden)]
    pub const unsafe fn new(
        name: &'static CStr,
        online: Option<Callback>,
        offline: Option<Callback>,
        nocalls: bool,
    ) -> Self {
        Self {
            name,
            online,
            offline,
            invoke: !nocalls,
        }
    }

    /// Installs the state (C `cpuhp_setup_state(CPUHP_AP_ONLINE_DYN, ...)`).
    ///
    /// Call it in process context, without the CPU hotplug lock, outside hotplug callbacks and
    /// not under an [`rcu::Guard`](crate::sync::rcu::Guard). Returns `EBUSY` when IRQs are off
    /// or the preemption count is raised (a preemptible-RCU read section does not show there,
    /// so it is not detected), `ENOSPC` when no dynamic state is left, or the error of `online`
    /// on a CPU.
    pub fn register(&'static self) -> Result<Registration> {
        if !task::in_task() || task::irqs_disabled() || task::preempt_count() != 0 {
            return Err(EBUSY);
        }
        // SAFETY: process context, as checked above. The name and the callbacks are 'static in
        // the module, and the Registration removes the state before the module can go away.
        // The callbacks are `extern "C" fn(unsigned int) -> int`, as cpuhp calls them.
        let ret = unsafe {
            bindings::__cpuhp_setup_state(
                bindings::cpuhp_state_CPUHP_AP_ONLINE_DYN,
                self.name.as_ptr().cast(),
                self.invoke,
                self.online
                    .map(|f| f as unsafe extern "C" fn(c_uint) -> c_int),
                self.offline
                    .map(|f| f as unsafe extern "C" fn(c_uint) -> c_int),
                false,
            )
        };
        // A dynamic state returns its number, which is positive.
        to_result(ret)?;
        Ok(Registration {
            state: ret as _,
            invoke: self.invoke,
        })
    }
}

/// An installed hotplug state; dropping it removes the state (C `cpuhp_remove_state()`).
///
/// Drop it in process context, without the CPU hotplug lock: it sleeps, and runs `offline` on
/// every online CPU unless the state was declared with `nocalls: true`. Do not leak it in a
/// module that can be unloaded: the kernel would keep calling into freed module code.
pub struct Registration {
    state: bindings::cpuhp_state,
    invoke: bool,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: state is the dynamic state that register() installed, removed only here.
        unsafe { bindings::__cpuhp_remove_state(self.state, self.invoke) };
    }
}

/// Converts a callback result to the C return value.
#[doc(hidden)]
pub fn __ret(result: Result) -> c_int {
    match result {
        Ok(()) => 0,
        Err(error) => error.to_errno(),
    }
}

/// The backend of [`cpuhp!`](crate::cpuhp).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __cpuhp {
    ($({ attrs: $attrs:tt, vis: [$vis:vis,], name: $name:ident, state: $state:literal,
         online: $online:tt, offline: $offline:tt, nocalls: ($nocalls:literal), },)*) => {
        $($crate::__cpuhp!(@state $attrs [$vis,] $name $state $online $offline $nocalls);)*
    };
    (@state [$($attrs:tt)*] [$vis:vis,] $name:ident $state:literal
        [$($online:path)?] [$($offline:path)?] $nocalls:literal) => {
        $($attrs)*
        /// Declared CPU hotplug state and its registration method.
        // SAFETY: the offline trampoline below returns 0.
        $vis static $name: $crate::cpuhp::State = unsafe {
            $crate::cpuhp::State::new(
                $crate::__c_str!($state),
                $crate::__cpuhp!(@online $($online)?),
                $crate::__cpuhp!(@offline $($offline)?),
                $nocalls,
            )
        };
    };
    (@online) => { ::core::option::Option::None };
    (@online $callback:path) => {{
        extern "C" fn lunar_cpuhp_online(cpu: $crate::ffi::c_uint) -> $crate::ffi::c_int {
            let callback: fn(u32) -> ::kernel::prelude::Result = $callback;
            $crate::cpuhp::__ret(callback(cpu))
        }
        ::core::option::Option::Some(lunar_cpuhp_online)
    }};
    (@offline) => { ::core::option::Option::None };
    (@offline $callback:path) => {{
        extern "C" fn lunar_cpuhp_offline(cpu: $crate::ffi::c_uint) -> $crate::ffi::c_int {
            let callback: fn(u32) = $callback;
            callback(cpu);
            0
        }
        ::core::option::Option::Some(lunar_cpuhp_offline)
    }};
}

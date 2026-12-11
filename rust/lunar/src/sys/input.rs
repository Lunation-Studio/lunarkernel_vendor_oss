// SPDX-License-Identifier: GPL-2.0

//! Input handlers: a function that sees the events of matching input devices.
//!
//! C header: [`include/linux/input.h`](srctree/include/linux/input.h)
//!
//! Declare a handler with [`lunar::input_handler!`](crate::input_handler!) and register it with
//! [`Handler::register`]; dropping the [`Registration`] unregisters it. lunar connects every
//! matching device: it allocates a handle named after the handler (or the `handle:` name, which
//! `/proc/bus/input/devices` lists under `Handlers=`), registers it and opens the device, and on
//! disconnect closes, unregisters and frees it, as the C handlers that only read events do.
//!
//! # Event context
//!
//! The event function runs in atomic context: the input core calls it from `input_event()` with
//! the device's `event_lock` held and IRQs disabled, inside an RCU read section, often from the
//! device driver's interrupt handler. It must not sleep or take a sleeping lock; queue work for
//! anything slow.
//!
//! ```ignore
//! // C: static void boost_event(struct input_handle *handle, unsigned int type,
//! //                            unsigned int code, int value) { ... }
//! //    static const struct input_device_id boost_ids[] = {
//! //            {
//! //                    .flags = INPUT_DEVICE_ID_MATCH_EVBIT |
//! //                             INPUT_DEVICE_ID_MATCH_ABSBIT,
//! //                    .evbit = { BIT_MASK(EV_ABS) },
//! //                    .absbit = { [BIT_WORD(ABS_MT_POSITION_X)] =
//! //                            BIT_MASK(ABS_MT_POSITION_X) |
//! //                            BIT_MASK(ABS_MT_POSITION_Y) },
//! //            },
//! //            {
//! //                    .flags = INPUT_DEVICE_ID_MATCH_EVBIT,
//! //                    .evbit = { BIT_MASK(EV_KEY) },
//! //            },
//! //            { },
//! //    };
//! //    static struct input_handler boost_handler = {
//! //            .event = boost_event,
//! //            .connect = boost_connect,       /* kzalloc, name "cpufreq", register, open */
//! //            .disconnect = boost_disconnect, /* close, unregister, kfree */
//! //            .name = "input-boost",
//! //            .id_table = boost_ids,
//! //    };
//! //    err = input_register_handler(&boost_handler);
//! //    ...
//! //    input_unregister_handler(&boost_handler);
//! fn boost_event(ty: u32, code: u32, value: i32) {}
//!
//! lunar::input_handler! {
//!     BOOST {
//!         name: c"input-boost",
//!         handle: c"cpufreq",
//!         event: boost_event,
//!         touchscreen {
//!             evbit: [EV_ABS],
//!             absbit: [ABS_MT_POSITION_X, ABS_MT_POSITION_Y],
//!         },
//!         keypad {
//!             evbit: [EV_KEY],
//!         },
//!     },
//! }
//!
//! let registration = BOOST.register()?;
//! ```

use crate::{
    bindings,
    ffi::{
        c_int,
        c_uint, //
    }, //
};
use core::{
    ffi::CStr,
    sync::atomic::{
        AtomicBool,
        Ordering, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*,
    types::Opaque, //
};

/// The event types and codes of `include/uapi/linux/input-event-codes.h` that handlers match on
/// most. An id row of [`lunar::input_handler!`](crate::input_handler!) can name them without an
/// import; another code can be written as its number.
pub mod codes {
    pub use crate::bindings::{
        ABS_CNT,
        ABS_MAX,
        ABS_MT_POSITION_X,
        ABS_MT_POSITION_Y,
        ABS_MT_PRESSURE,
        ABS_MT_SLOT,
        ABS_MT_TOUCH_MAJOR,
        ABS_MT_TRACKING_ID,
        ABS_PRESSURE,
        ABS_X,
        ABS_Y,
        ABS_Z,
        BTN_LEFT,
        BTN_MOUSE,
        BTN_RIGHT,
        BTN_TOOL_FINGER,
        BTN_TOUCH,
        EV_ABS,
        EV_CNT,
        EV_FF,
        EV_FF_STATUS,
        EV_KEY,
        EV_LED,
        EV_MAX,
        EV_MSC,
        EV_PWR,
        EV_REL,
        EV_REP,
        EV_SND,
        EV_SW,
        EV_SYN,
        KEY_CNT,
        KEY_MAX,
        KEY_POWER,
        KEY_VOLUMEDOWN,
        KEY_VOLUMEUP, //
    };
}

pub use codes::*;

type Word = bindings::kernel_ulong_t;

/// Sets the bit of each code in a bitmap of `struct input_device_id`.
const fn bits<const N: usize>(mut words: [Word; N], codes: &[u32]) -> [Word; N] {
    let mut i = 0;
    while i < codes.len() {
        let word = codes[i] as usize / Word::BITS as usize;
        assert!(word < N, "input code out of range for this bitmap");
        words[word] |= 1 << (codes[i] % Word::BITS);
        i += 1;
    }
    words
}

/// One row of an input handler's id table (C `struct input_device_id`).
///
/// Each method adds a match on one bitmap of the device: the device matches when it has every
/// listed bit, as `INPUT_DEVICE_ID_MATCH_*BIT` does in C. [`lunar::input_handler!`]
/// (crate::input_handler!) builds the rows from its id blocks.
#[repr(transparent)]
pub struct Id(bindings::input_device_id);

macro_rules! matches_on {
    ($($(#[$doc:meta])* $method:ident: $field:ident, $flag:ident;)*) => {
        $(
            $(#[$doc])*
            pub const fn $method(mut self, codes: &[u32]) -> Self {
                self.0.flags |= bindings::$flag as Word;
                self.0.$field = bits(self.0.$field, codes);
                self
            }
        )*
    };
}

impl Id {
    /// The all-zero row that ends a C id table.
    pub const END: Self = Self::new();

    /// A row that matches no bitmap yet.
    pub const fn new() -> Self {
        Self(bindings::input_device_id {
            flags: 0,
            bustype: 0,
            vendor: 0,
            product: 0,
            version: 0,
            evbit: [0; _EV],
            keybit: [0; _KEY],
            relbit: [0; _REL],
            absbit: [0; _ABS],
            mscbit: [0; _MSC],
            ledbit: [0; _LED],
            sndbit: [0; _SND],
            ffbit: [0; _FF],
            swbit: [0; _SW],
            propbit: [0; _PROP],
            driver_info: 0,
        })
    }

    matches_on! {
        /// Event types (`EV_*`, C `.evbit`).
        evbit: evbit, INPUT_DEVICE_ID_MATCH_EVBIT;
        /// Keys and buttons (`KEY_*`, `BTN_*`, C `.keybit`).
        keybit: keybit, INPUT_DEVICE_ID_MATCH_KEYBIT;
        /// Relative axes (`REL_*`, C `.relbit`).
        relbit: relbit, INPUT_DEVICE_ID_MATCH_RELBIT;
        /// Absolute axes (`ABS_*`, C `.absbit`).
        absbit: absbit, INPUT_DEVICE_ID_MATCH_ABSBIT;
        /// Miscellaneous events (`MSC_*`, C `.mscbit`).
        mscbit: mscbit, INPUT_DEVICE_ID_MATCH_MSCIT;
        /// LEDs (`LED_*`, C `.ledbit`).
        ledbit: ledbit, INPUT_DEVICE_ID_MATCH_LEDBIT;
        /// Sounds (`SND_*`, C `.sndbit`).
        sndbit: sndbit, INPUT_DEVICE_ID_MATCH_SNDBIT;
        /// Force feedback effects (`FF_*`, C `.ffbit`).
        ffbit: ffbit, INPUT_DEVICE_ID_MATCH_FFBIT;
        /// Switches (`SW_*`, C `.swbit`).
        swbit: swbit, INPUT_DEVICE_ID_MATCH_SWBIT;
        /// Device properties (`INPUT_PROP_*`, C `.propbit`).
        propbit: propbit, INPUT_DEVICE_ID_MATCH_PROPBIT;
    }
}

/// The lengths of the bitmaps of `struct input_device_id`, as bindgen sized them.
const fn len<const N: usize>(_: fn(&bindings::input_device_id) -> &[Word; N]) -> usize {
    N
}

const _EV: usize = len(|id| &id.evbit);
const _KEY: usize = len(|id| &id.keybit);
const _REL: usize = len(|id| &id.relbit);
const _ABS: usize = len(|id| &id.absbit);
const _MSC: usize = len(|id| &id.mscbit);
const _LED: usize = len(|id| &id.ledbit);
const _SND: usize = len(|id| &id.sndbit);
const _FF: usize = len(|id| &id.ffbit);
const _SW: usize = len(|id| &id.swbit);
const _PROP: usize = len(|id| &id.propbit);

/// The signature of `struct input_handler.event`.
#[doc(hidden)]
pub type Event = unsafe extern "C" fn(*mut bindings::input_handle, c_uint, c_uint, c_int);

/// An input handler declared by [`lunar::input_handler!`](crate::input_handler!).
pub struct Handler {
    raw: Opaque<bindings::input_handler>,
    registered: AtomicBool,
}

// SAFETY: the C handler is only changed by the input core under its own lock, while registered;
// registration is exclusive through `registered`. The names and id table it points to are static.
unsafe impl Sync for Handler {}

impl Handler {
    /// Builds a handler with lunar's connect and disconnect callbacks.
    ///
    /// # Safety
    /// `event` must be callable in the event context that the module documentation describes,
    /// with any handle that the input core passes.
    #[doc(hidden)]
    pub const unsafe fn new(name: &'static CStr, ids: &'static [Id], event: Event) -> Self {
        // SAFETY: the caller guarantees what with_handle requires.
        unsafe { Self::with_handle(name, name, ids, event) }
    }

    /// Registers the handler (C `input_register_handler()`), which connects every matching
    /// device at once. Returns `EBUSY` while the handler is registered already.
    ///
    /// Call in process context; it may sleep.
    pub fn register(&'static self) -> Result<Registration> {
        if self.registered.swap(true, Ordering::Acquire) {
            return Err(EBUSY);
        }
        // SAFETY: the handler is static and not registered; its callbacks and tables are
        // permanent for as long as the Registration lives.
        let result = to_result(unsafe { bindings::input_register_handler(self.raw.get()) });
        if let Err(error) = result {
            self.registered.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(Registration { handler: self })
    }
}

/// A registered input handler; dropping it unregisters the handler (C
/// `input_unregister_handler()`), which disconnects every device and waits until no event call
/// is running. Dropping may sleep.
pub struct Registration {
    handler: &'static Handler,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: this registration registered the handler, which stays registered until now.
        unsafe { bindings::input_unregister_handler(self.handler.raw.get()) };
        self.handler.registered.store(false, Ordering::Release);
    }
}

// Keep new impl blocks after the original ones: their order participates in Rust export names.
impl Handler {
    /// Builds a handler whose handles get the name `handle` (C `handle->name`); the handler's own
    /// name stays `name`. [`new`](Self::new) names the handles after the handler.
    ///
    /// # Safety
    /// As for [`new`](Self::new).
    #[doc(hidden)]
    pub const unsafe fn with_handle(
        name: &'static CStr,
        handle: &'static CStr,
        ids: &'static [Id],
        event: Event,
    ) -> Self {
        let mut i = 0;
        while i + 1 < ids.len() {
            assert!(ids[i].0.flags != 0, "an input id row matches nothing");
            i += 1;
        }
        assert!(
            !ids.is_empty() && ids[ids.len() - 1].0.flags == 0,
            "the id table must end with Id::END"
        );
        Self {
            raw: Opaque::new(bindings::input_handler {
                event: Some(event),
                connect: Some(bindings::shim_input_connect),
                disconnect: Some(bindings::shim_input_disconnect),
                name: name.as_ptr().cast(),
                id_table: ids.as_ptr().cast(),
                // lunar's connect names each handle with this string.
                private: handle.as_ptr().cast_mut().cast(),
                // SAFETY: the other fields accept zero or NULL; input_register_handler()
                // initializes the lists.
                ..unsafe { core::mem::zeroed() }
            }),
            registered: AtomicBool::new(false),
        }
    }
}

/// The backend of [`lunar::input_handler!`](crate::input_handler!).
#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __input_handler {
    ($({ attrs: $attrs:tt, vis: [$vis:vis,], name: $name:ident, device: $device:literal,
         handle: $handle:literal, event: ($event:path),
         ids: [$({ $($key:ident: [$($code:expr),* $(,)?],)* },)*], },)*) => {
        $($crate::__input_handler!(@handler $attrs [$vis,] $name $device $handle $event
            [$({ $($key [$($code),*])* })*]);)*
    };
    (@handler [$($attrs:tt)*] [$vis:vis,] $name:ident $device:literal $handle:literal
        $event:path [$({ $($key:ident [$($code:expr),*])* })*]) => {
        $($attrs)*
        /// Declared input handler and its registration method.
        $vis static $name: $crate::input::Handler = {
            unsafe extern "C" fn lunar_event(
                _: *mut $crate::bindings::input_handle,
                ty: $crate::ffi::c_uint,
                code: $crate::ffi::c_uint,
                value: $crate::ffi::c_int,
            ) {
                let callback: fn(u32, u32, i32) = $event;
                callback(ty, code, value);
            }
            const IDS: &[$crate::input::Id] = {
                #[allow(unused_imports, reason = "an id row may give every code as a number")]
                use $crate::input::codes::*;
                &[$($crate::input::Id::new()$(.$key(&[$($code),*]))*,)* $crate::input::Id::END]
            };
            // SAFETY: lunar_event has the type of the event slot and only calls a safe function
            // that takes plain numbers.
            unsafe {
                $crate::input::Handler::with_handle(
                    $crate::__c_str!($device),
                    $crate::__c_str!($handle),
                    IDS,
                    lunar_event,
                )
            }
        };
    };
}

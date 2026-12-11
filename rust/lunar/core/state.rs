// SPDX-License-Identifier: GPL-2.0

//! State center of the lunar core (`core/state`).
//!
//! Six system-wide state items, each fed by prioritized providers and read in any context (the
//! top app not in NMI):
//!
//! ```ignore
//! if state::display() == state::Display::On { /* ... */ }
//!
//! struct Watch;
//! impl state::Observer for Watch {
//!     fn changed(&self, event: &state::Event) {
//!         pr_info!("display {:?}\n", event.display());
//!     }
//! }
//! let _sub = state::subscribe(state::Topic::Display, Watch)?;
//!
//! let provider = state::Provider::register(state::Topic::Display, state::Priority::Soc,
//!                                          c"my_panel")?;
//! provider.report_display(state::Display::On)?;
//! ```
//!
//! The C equivalent is `<lunar/state.h>`: `lunar_state_get()`, `lunar_state_top_app()`,
//! `lunar_state_register()` with a `notifier_block` whose data is a `struct lunar_state_event`,
//! and `lunar_state_provider_add()`/`lunar_state_report()`.
//!
//! Subscribers run in process context from the topic's work item and may sleep; consecutive
//! changes are merged, so a subscriber sees the latest stable value. The functions of
//! `core/state` are not exported, so the generic [`subscribe`] and [`Registration`] only convert
//! and call nongeneric functions of this module.

use core::ptr;
use kernel::types::Opaque;
use lunar::{
    bindings,
    error::to_result,
    ffi::{
        c_int,
        c_ulong,
        c_void, //
    },
    prelude::*, //
};

const UNKNOWN: u64 = 0;
const CHARGING_KIND_MASK: u64 = 0xff;
const CHARGING_ACTIVE: u64 = 1 << 8;
const TOP_APP_NONE: u64 = 1 << 63;

/// A state item (`enum lunar_state_topic`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    /// The display: off, doze or on, debounced.
    Display,
    /// External power and whether the battery charges.
    Charging,
    /// The thermal level.
    Thermal,
    /// The process that entered the top-app cpuset last and is still there.
    TopApp,
    /// The kind of foreground use: game, video, camera, navigation or other.
    Category,
    /// The power mode that the user chose for the focused app.
    PowerMode,
}

impl Topic {
    fn raw(self) -> u32 {
        match self {
            Topic::Display => 0,
            Topic::Charging => 1,
            Topic::Thermal => 2,
            Topic::TopApp => 3,
            Topic::Category => 4,
            Topic::PowerMode => 5,
        }
    }

    fn from_raw(raw: u32) -> Option<Self> {
        Some(match raw {
            0 => Topic::Display,
            1 => Topic::Charging,
            2 => Topic::Thermal,
            3 => Topic::TopApp,
            4 => Topic::Category,
            5 => Topic::PowerMode,
            _ => return None,
        })
    }
}

/// The display state (`LUNAR_DISPLAY_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// No provider has reported.
    Unknown,
    /// The panel is off.
    Off,
    /// Always-on display or another low-power mode.
    Doze,
    /// The panel is on.
    On,
}

impl Display {
    fn from_raw(raw: u64) -> Self {
        match raw {
            1 => Display::Off,
            2 => Display::Doze,
            3 => Display::On,
            _ => Display::Unknown,
        }
    }

    fn raw(self) -> u64 {
        match self {
            Display::Unknown => UNKNOWN,
            Display::Off => 1,
            Display::Doze => 2,
            Display::On => 3,
        }
    }
}

/// The kind of external power (`LUNAR_CHARGING_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeKind {
    /// No provider has reported.
    Unknown,
    /// No external power.
    None,
    /// A wired supply.
    Wired,
    /// A wireless supply.
    Wireless,
}

/// The charging state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charging {
    /// The external power.
    pub kind: ChargeKind,
    /// Whether a battery reports that it is charging.
    pub active: bool,
}

impl Charging {
    fn from_raw(raw: u64) -> Self {
        let kind = match raw & CHARGING_KIND_MASK {
            1 => ChargeKind::None,
            2 => ChargeKind::Wired,
            3 => ChargeKind::Wireless,
            _ => ChargeKind::Unknown,
        };
        Charging {
            kind,
            active: raw & CHARGING_ACTIVE != 0,
        }
    }

    fn raw(self) -> u64 {
        let kind = match self.kind {
            ChargeKind::Unknown => return UNKNOWN,
            ChargeKind::None => 1,
            ChargeKind::Wired => 2,
            ChargeKind::Wireless => 3,
        };
        if self.active {
            kind | CHARGING_ACTIVE
        } else {
            kind
        }
    }
}

/// The thermal state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thermal {
    /// No provider has reported.
    Unknown,
    /// A thermal level, 0 being the coolest.
    Level(u32),
}

impl Thermal {
    fn from_raw(raw: u64) -> Self {
        match raw {
            UNKNOWN => Thermal::Unknown,
            level => Thermal::Level(u32::try_from(level - 1).unwrap_or(u32::MAX)),
        }
    }

    fn raw(self) -> u64 {
        match self {
            Thermal::Unknown => UNKNOWN,
            Thermal::Level(level) => u64::from(level) + 1,
        }
    }
}

/// The top app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TopApp {
    /// Its thread group.
    pub tgid: i32,
    /// Its uid.
    pub uid: u32,
    /// Boot time in ms at which it became the top app.
    pub since_ms: u32,
}

impl TopApp {
    fn from_raw(raw: u64, since_ms: u32) -> Option<Self> {
        if raw == UNKNOWN || raw & TOP_APP_NONE != 0 {
            return None;
        }
        Some(TopApp {
            tgid: (raw & 0xffff_ffff) as u32 as i32,
            uid: ((raw >> 32) & 0x7fff_ffff) as u32,
            since_ms,
        })
    }
}

/// The kind of foreground use (`LUNAR_CATEGORY_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// No provider has reported.
    Unknown,
    /// A game.
    Game,
    /// Video playback.
    Video,
    /// The camera.
    Camera,
    /// Navigation.
    Navigation,
    /// Known to be none of the above (`LUNAR_CATEGORY_OTHER`), as user space reports it.
    Other,
}

impl Category {
    fn from_raw(raw: u64) -> Self {
        match raw {
            1 => Category::Game,
            2 => Category::Video,
            3 => Category::Camera,
            4 => Category::Navigation,
            5 => Category::Other,
            _ => Category::Unknown,
        }
    }

    fn raw(self) -> u64 {
        match self {
            Category::Unknown => UNKNOWN,
            Category::Game => 1,
            Category::Video => 2,
            Category::Camera => 3,
            Category::Navigation => 4,
            Category::Other => 5,
        }
    }
}

/// The priority of a provider (`LUNAR_STATE_PRIO_*`); the highest known value wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// A source that is not vendor-specific, such as a generic kernel source (0).
    Generic,
    /// The user-space state daemon (5, `LUNAR_STATE_PRIO_USERSPACE`): in the generic class, so
    /// bit 0 of `provider_mask` masks it, and below every SoC or OEM source.
    Userspace,
    /// A SoC vendor source.
    Soc,
    /// A brand-specific source.
    Oem,
    /// Tests.
    Test,
}

impl Priority {
    fn raw(self) -> u8 {
        match self {
            Priority::Generic => 0,
            Priority::Userspace => 5,
            Priority::Soc => 10,
            Priority::Oem => 20,
            Priority::Test => 30,
        }
    }
}

/// The stable value of `topic` in the encoding of `<lunar/state.h>`; any context.
#[doc(hidden)]
pub fn get_raw(topic: Topic) -> u64 {
    // SAFETY: an FFI call with no requirements; the topic is in range.
    unsafe { bindings::lunar_state_get(topic.raw()) }
}

/// The raw value of `topic`, before the debounce of display; any context.
#[doc(hidden)]
pub fn get_unstable_raw(topic: Topic) -> u64 {
    // SAFETY: an FFI call with no requirements; the topic is in range.
    unsafe { bindings::lunar_state_get_raw(topic.raw()) }
}

/// The stable display state; any context.
pub fn display() -> Display {
    Display::from_raw(get_raw(Topic::Display))
}

/// The display state before the debounce; any context.
pub fn display_raw() -> Display {
    Display::from_raw(get_unstable_raw(Topic::Display))
}

/// The charging state; any context.
pub fn charging() -> Charging {
    Charging::from_raw(get_raw(Topic::Charging))
}

/// The thermal state; any context.
pub fn thermal() -> Thermal {
    Thermal::from_raw(get_raw(Topic::Thermal))
}

/// The top app; `None` when there is none or it is unknown. Any context but NMI: it retries a
/// sequence count that the work item writes with interrupts off.
pub fn top_app() -> Option<TopApp> {
    let mut out = bindings::lunar_state_top_app {
        tgid: 0,
        uid: 0,
        since_ms: 0,
    };
    // SAFETY: `out` is a valid, exclusively borrowed structure for the call.
    if !unsafe { bindings::lunar_state_top_app(&mut out) } {
        return None;
    }
    Some(TopApp {
        tgid: out.tgid,
        uid: out.uid,
        since_ms: out.since_ms,
    })
}

/// The category; any context.
pub fn category() -> Category {
    Category::from_raw(get_raw(Topic::Category))
}

/// The power mode; any context.
pub fn power_mode() -> PowerMode {
    PowerMode::from_raw(get_raw(Topic::PowerMode))
}

/// Boot time in ms of the last stable change of `topic`, 0 when it never changed. Any context.
pub fn since_ms(topic: Topic) -> u32 {
    // SAFETY: an FFI call with no requirements; the topic is in range.
    unsafe { bindings::lunar_state_since_ms(topic.raw()) }
}

/// A stable change of a topic, as subscribers receive it.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    /// The topic that changed.
    pub topic: Topic,
    /// The new value, in the encoding of `<lunar/state.h>`.
    pub value: u64,
    /// The previous value, in the same encoding.
    pub prev: u64,
    /// Boot time in ms of the change.
    pub since_ms: u32,
}

impl Event {
    /// The new display state, for a display event.
    pub fn display(&self) -> Option<Display> {
        (self.topic == Topic::Display).then(|| Display::from_raw(self.value))
    }

    /// The new charging state, for a charging event.
    pub fn charging(&self) -> Option<Charging> {
        (self.topic == Topic::Charging).then(|| Charging::from_raw(self.value))
    }

    /// The new thermal state, for a thermal event.
    pub fn thermal(&self) -> Option<Thermal> {
        (self.topic == Topic::Thermal).then(|| Thermal::from_raw(self.value))
    }

    /// The new top app, for a top_app event that names one.
    pub fn top_app(&self) -> Option<TopApp> {
        if self.topic != Topic::TopApp {
            return None;
        }
        TopApp::from_raw(self.value, self.since_ms)
    }

    /// The new category, for a category event.
    pub fn category(&self) -> Option<Category> {
        (self.topic == Topic::Category).then(|| Category::from_raw(self.value))
    }

    /// The new power mode, for a power_mode event.
    pub fn power_mode(&self) -> Option<PowerMode> {
        (self.topic == Topic::PowerMode).then(|| PowerMode::from_raw(self.value))
    }
}

/// A subscriber of one topic.
pub trait Observer: Send + Sync + 'static {
    /// Called in process context from core/state's work item; may sleep, but must not drop a
    /// [`Registration`] of the same topic.
    fn changed(&self, event: &Event);
}

#[repr(C)]
struct Subscription<T> {
    nb: Opaque<bindings::notifier_block>,
    observer: T,
}

/// A subscription; unsubscribes on drop and waits for running callbacks (process context).
///
/// Do not drop a `Registration` from a callback of its topic, its own or another subscriber's:
/// the drop would wait for that callback to return and never does. Hand it to a work item
/// instead.
pub struct Registration<T: Observer> {
    sub: KBox<Subscription<T>>,
    topic: Topic,
}

// SAFETY: `T` is `Send`; the notifier block stays at a fixed address until drop unregisters it.
unsafe impl<T: Observer> Send for Registration<T> {}

// SAFETY: the chain only calls `T::changed` through `&T`, and `T` is `Sync`.
unsafe impl<T: Observer> Sync for Registration<T> {}

/// Subscribes `observer` to the stable changes of `topic`; process context.
pub fn subscribe<T: Observer>(topic: Topic, observer: T) -> Result<Registration<T>> {
    let sub = KBox::new(
        Subscription {
            nb: Opaque::uninit(),
            observer,
        },
        GFP_KERNEL,
    )?;
    // SAFETY: the box keeps the unpublished block at a fixed address until drop unregisters it;
    // the callback is monomorphized for this `Subscription<T>`.
    unsafe { subscribe_raw(topic, sub.nb.get(), Some(state_event::<T>)) }?;
    Ok(Registration { sub, topic })
}

impl<T: Observer> Drop for Registration<T> {
    fn drop(&mut self) {
        // SAFETY: `subscribe` registered this block on this topic.
        unsafe { unsubscribe_raw(self.topic, self.sub.nb.get()) };
    }
}

/// The type of a notifier callback.
#[doc(hidden)]
pub type NotifierCall =
    Option<unsafe extern "C" fn(*mut bindings::notifier_block, c_ulong, *mut c_void) -> c_int>;

/// Initializes `nb` with `call` and registers it on `topic`.
///
/// # Safety
///
/// `nb` must be unpublished storage that stays valid until [`unsubscribe_raw`], and `call` must
/// accept it.
#[doc(hidden)]
pub unsafe fn subscribe_raw(
    topic: Topic,
    nb: *mut bindings::notifier_block,
    call: NotifierCall,
) -> Result {
    // SAFETY: per the caller.
    unsafe {
        ptr::write(
            nb,
            bindings::notifier_block {
                notifier_call: call,
                next: ptr::null_mut(),
                priority: 0,
            },
        );
        to_result(bindings::lunar_state_register(topic.raw(), nb))
    }
}

/// Unregisters `nb` from `topic` and waits for running callbacks.
///
/// # Safety
///
/// `nb` must have been registered on `topic` by [`subscribe_raw`].
#[doc(hidden)]
pub unsafe fn unsubscribe_raw(topic: Topic, nb: *mut bindings::notifier_block) {
    // SAFETY: per the caller; the SRCU chain waits for callbacks before returning.
    unsafe { bindings::lunar_state_unregister(topic.raw(), nb) };
}

/// # Safety
///
/// `nb` is the block of a registered `Subscription<T>`; `data` is the chain's event.
unsafe extern "C" fn state_event<T: Observer>(
    nb: *mut bindings::notifier_block,
    _action: c_ulong,
    data: *mut c_void,
) -> c_int {
    // SAFETY: the block is the first field of the `repr(C)` subscription, which unregistering
    // keeps alive until this call returns; the observer is only shared. core/state passes a
    // `struct lunar_state_event` that lives for the call.
    let (sub, ev) = unsafe {
        (
            &*nb.cast::<Subscription<T>>(),
            &*data.cast::<bindings::lunar_state_event>(),
        )
    };
    if let Some(topic) = Topic::from_raw(ev.topic) {
        sub.observer.changed(&Event {
            topic,
            value: ev.value,
            prev: ev.prev,
            since_ms: ev.since_ms,
        });
    }
    0
}

/// A provider of one topic; unregisters on drop (process context).
///
/// The `report_*` methods work in any context except NMI, and not with a runqueue lock or a
/// task's `pi_lock` held (scheduler hooks): a change queues a work item, which may wake a worker.
///
/// The top_app topic has no Rust providers: its source is core/ctx.
pub struct Provider {
    raw: KBox<Opaque<bindings::lunar_state_provider>>,
    topic: Topic,
}

// SAFETY: the provider is removed only by drop, which has exclusive access.
unsafe impl Send for Provider {}

// SAFETY: core/state serializes reports of one topic under its own lock.
unsafe impl Sync for Provider {}

impl Provider {
    /// Adds a provider of `topic`.
    ///
    /// `name` is `[a-z0-9_]{1,15}` and copied; `EINVAL` otherwise, and for top_app. `ENOSPC`
    /// when the topic has four providers already. Process context.
    pub fn register(topic: Topic, priority: Priority, name: &CStr) -> Result<Self> {
        if topic == Topic::TopApp {
            return Err(EINVAL);
        }
        let raw: KBox<Opaque<bindings::lunar_state_provider>> =
            KBox::new(Opaque::uninit(), GFP_KERNEL)?;
        let p = raw.get();
        // SAFETY: `p` is unpublished boxed storage; zero is valid for every field. core/state
        // copies `name` during the call and keeps `p` until drop removes it.
        unsafe {
            ptr::write_bytes(p, 0, 1);
            (*p).name = name.as_ptr().cast();
            (*p).priority = priority.raw();
            to_result(bindings::lunar_state_provider_add(topic.raw(), p))?;
        }
        Ok(Provider { raw, topic })
    }

    fn report(&self, topic: Topic, value: u64) -> Result {
        if topic != self.topic {
            return Err(EINVAL);
        }
        // SAFETY: the provider was added and stays until drop.
        unsafe { bindings::lunar_state_report(self.raw.get(), value) };
        Ok(())
    }

    /// Reports the display state; see [`Provider`] for the context. `EINVAL` for a provider of another
    /// topic.
    pub fn report_display(&self, value: Display) -> Result {
        self.report(Topic::Display, value.raw())
    }

    /// Reports the charging state; see [`Provider`] for the context. `EINVAL` for a provider of another
    /// topic.
    pub fn report_charging(&self, value: Charging) -> Result {
        self.report(Topic::Charging, value.raw())
    }

    /// Reports the thermal state; see [`Provider`] for the context. `EINVAL` for a provider of another
    /// topic.
    pub fn report_thermal(&self, value: Thermal) -> Result {
        self.report(Topic::Thermal, value.raw())
    }

    /// Reports the category; see [`Provider`] for the context. `EINVAL` for a provider of another
    /// topic.
    pub fn report_category(&self, value: Category) -> Result {
        self.report(Topic::Category, value.raw())
    }

    /// Reports the power mode; see [`Provider`] for the context. `EINVAL` for a provider of
    /// another topic.
    pub fn report_power_mode(&self, value: PowerMode) -> Result {
        self.report(Topic::PowerMode, value.raw())
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        // SAFETY: the provider was added in `register` and is removed once.
        unsafe { bindings::lunar_state_provider_remove(self.raw.get()) };
    }
}

// New impl blocks go after every older one: the symbol names of the crate's exports include the
// index of their impl block in this module. Derived impls are counted after the written ones and
// export nothing.

/// The power mode that the user chose for the focused app (`LUNAR_POWER_MODE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PowerMode {
    /// No provider has reported.
    Unknown,
    /// Save power.
    Powersave,
    /// The default balance of power and performance.
    Balance,
    /// Performance; reserved, the daemon does not report it yet.
    Performance,
}

impl PowerMode {
    fn from_raw(raw: u64) -> Self {
        match raw {
            1 => PowerMode::Powersave,
            2 => PowerMode::Balance,
            3 => PowerMode::Performance,
            _ => PowerMode::Unknown,
        }
    }

    fn raw(self) -> u64 {
        match self {
            PowerMode::Unknown => UNKNOWN,
            PowerMode::Powersave => 1,
            PowerMode::Balance => 2,
            PowerMode::Performance => 3,
        }
    }
}

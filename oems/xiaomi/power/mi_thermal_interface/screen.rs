// SPDX-License-Identifier: GPL-2.0
//! Screen state from the primary panel notifier, reported to sysfs readers and core/state.

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicU8,
    Ordering, //
};

use lunar::ffi::c_int;

use lunar::{
    of::Node,
    prelude::*,
    sync::StaticMutex,
    workqueue::{
        DelayedWorkFn,
        WorkContext, //
    }, //
};

use crate::ffi;

use crate::mailbox::{
    locked,
    notify,
    State, //
};

/// What the screen lock serializes besides the notifications themselves. The display provider
/// is kept here, not in `STATE`: `ScreenWork` holds `STATE` while it subscribes, so a callback
/// that came in during the subscription would deadlock on `STATE`.
pub(crate) struct Screen {
    /// The display provider of core/state; `None` when its registration failed.
    #[cfg(CONFIG_LUNAR_CORE_STATE)]
    pub(crate) display: Option<lunar_core::state::Provider>,
}

pub(crate) struct ScreenWork;

impl DelayedWorkFn for ScreenWork {
    fn run(&self, context: &WorkContext<'_>) {
        locked(|state| {
            let Some(node) = Node::by_name(c"thermal-screen") else {
                pr_err!("screen_state_check ERROR: Cannot find node with panel!");
                builtin_screen_retry(state, context);
                return;
            };
            for index in 0..node.panel_count() {
                match ffi::Panel::at(&node, index) {
                    Err(_) => {
                        state.panel = None;
                        continue;
                    }
                    Ok(panel) => {
                        state.panel = panel;
                        break;
                    }
                }
            }
            if let Some(panel) = &state.panel {
                if state.panel_attempted {
                    return;
                }
                state.panel_attempted = true;
                match panel.subscribe() {
                    Ok(Some(registration)) => state.registration = Some(registration),
                    Ok(None) => {
                        if !PANEL_WARNED.swap(true, Ordering::Relaxed) {
                            pr_err!("panel notifier provider unavailable\n");
                        }
                        if builtin_screen_retry(state, context) {
                            state.panel_attempted = false;
                            return;
                        }
                        pr_err!("screen_state_check:Failed to register for prim_panel events\n");
                    }
                    Err(_) => {
                        pr_err!("screen_state_check:Failed to register for prim_panel events\n")
                    }
                }
            } else if state.retries >= 1 {
                pr_err!(
                    "screen_state_check:prim_panel is NULL Failed to register for panel events\n"
                );
                state.retries -= 1;
                context.schedule(1250);
            }
        });
    }
}

pub(crate) static SCREEN_LOCK: StaticMutex<Screen> = StaticMutex::new(Screen {
    #[cfg(CONFIG_LUNAR_CORE_STATE)]
    display: None,
});

static SCREEN_LIGHT: AtomicU8 = AtomicU8::new(0);

pub(crate) static SCREEN_STATE: AtomicU8 = AtomicU8::new(0);

static SCREEN_LAST: AtomicI32 = AtomicI32::new(0);

static PANEL_WARNED: AtomicBool = AtomicBool::new(false);

pub(crate) fn screen_event(tag: c_int, valid: bool, event: c_int, early: bool) {
    if !valid {
        pr_err!("screen_state_for_thermal_callback:Invalid notification\n");
        return;
    }
    if early {
        return;
    }
    let screen = SCREEN_LOCK.lock().expect("screen mutex initialized");
    if tag == 1 {
        match event {
            1 | 3 => SCREEN_LIGHT.store(0, Ordering::Relaxed),
            2 => SCREEN_LIGHT.store(1, Ordering::Relaxed),
            _ => return,
        }
        // Under the screen lock, so that core/state sees the events in their order.
        #[cfg(CONFIG_LUNAR_CORE_STATE)]
        report_display(&screen, event);
    }
    let value = SCREEN_LIGHT.load(Ordering::Relaxed);
    SCREEN_STATE.store(value, Ordering::Release);
    if SCREEN_LAST.load(Ordering::Relaxed) != value as i32 {
        notify(c"screen_state");
        SCREEN_LAST.store(
            SCREEN_STATE.load(Ordering::Acquire) as i32,
            Ordering::Relaxed,
        );
    }
    // The screen lock covers the notification too.
    drop(screen);
}

/// Reports a primary-panel event (1 off, 2 on, 3 low power) to core/state.
#[cfg(CONFIG_LUNAR_CORE_STATE)]
fn report_display(screen: &Screen, event: c_int) {
    use lunar_core::state::Display;
    let value = match event {
        1 => Display::Off,
        2 => Display::On,
        3 => Display::Doze,
        _ => return,
    };
    if let Some(provider) = &screen.display {
        // Fails only for a provider of another topic.
        let _ = provider.report_display(value);
    }
}

/// Registers the display provider; a failure only logs, and the screen node works as before.
#[cfg(CONFIG_LUNAR_CORE_STATE)]
pub(crate) fn register_display() {
    use lunar_core::state::{
        Priority,
        Provider,
        Topic, //
    };
    let provider = Provider::register(Topic::Display, Priority::Oem, c"mi_thermal");
    if let Err(error) = &provider {
        pr_warn!(
            "display provider registration error: {}\n",
            error.to_errno()
        );
    }
    SCREEN_LOCK
        .lock()
        .expect("screen mutex initialized")
        .display = provider.ok();
}

fn builtin_screen_retry(state: &mut State, context: &WorkContext<'_>) -> bool {
    if cfg!(MODULE) || state.retries < 1 {
        return false;
    }
    state.retries -= 1;
    context.schedule(1250);
    true
}

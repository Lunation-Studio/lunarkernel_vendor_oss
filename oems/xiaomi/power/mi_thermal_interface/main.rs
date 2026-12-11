// SPDX-License-Identifier: GPL-2.0
//! Stock thermal mailboxes with native subsystem ownership; private thermal layout is in ffi/.
//! The stock_os3 option selects the HyperOS 3 stock attribute set, panel client and charger
//! backend.
#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};

use lunar::{
    of::Node,
    prelude::*,
    sync::Arc,
    workqueue::{
        DelayedWork,
        DelayedWorkFn,
        Queue,
        WorkContext, //
    }, //
};

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use crate::cpus::cpu_limit;

use crate::cpus::init_cpus;

use crate::charger::{
    UsbObserver,
    UsbWork,
    USB_SAMPLE_LOCK, //
};

#[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
use crate::mailbox::files_retry;

use crate::mailbox::{
    devices_ready,
    files_exit,
    files_init,
    locked,
    FILES,
    STATE, //
};

#[cfg(CONFIG_LUNAR_CORE_STATE)]
use crate::screen::register_display;

use crate::screen::{
    ScreenWork,
    SCREEN_LOCK, //
};

mod ffi;

mod charger;
mod cpus;
mod mailbox;
mod screen;
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
mod zones;

lunar::module! {
    type: ThermalInterface,
    name: "mi_thermal_interface",
    description: "Xiaomi thermal and power-save sysfs interface, in Rust",
}

/// Late-init retry budget: 120 tries at 5 s, the same 10 minutes the
/// builtin screen work allows. Stock retries without limit.
const LATE_INIT_RETRIES: u32 = 120;

struct RetryWork {
    left: AtomicU32,
}

impl DelayedWorkFn for RetryWork {
    fn run(&self, context: &WorkContext<'_>) {
        #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
        if late_init() {
            return;
        }
        #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
        if files_retry() {
            return;
        }
        let left = self.left.load(Ordering::Relaxed);
        if left == 0 {
            pr_err!("mi_thermal_interface_init:late init still not ready, stop retrying\n");
            return;
        }
        self.left.store(left - 1, Ordering::Relaxed);
        context.schedule(1250);
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
fn late_init() -> bool {
    let cpus_ready = locked(|state| {
        let ready = init_cpus(state);
        for id in 0..state.pending.len() {
            if state.cpus.iter().flatten().any(|cpu| cpu.id == id as u32) {
                if let Some(frequency) = state.pending[id].take() {
                    cpu_limit(state, id as u32, frequency);
                }
            }
        }
        ready
    });
    files_init();
    cpus_ready && devices_ready()
}

struct ThermalInterface {
    retry: Option<DelayedWork<RetryWork>>,
    notifier: Option<lunar::notifier::SupplyNotifier<UsbObserver>>,
    usb: Option<Arc<DelayedWork<UsbWork>>>,
    screen: Option<DelayedWork<ScreenWork>>,
}

impl lunar::Module for ThermalInterface {
    fn init(_: &'static ThisModule) -> Result<Self> {
        STATE.init(c"thermal_state")?;
        FILES.init(c"thermal_files")?;
        SCREEN_LOCK.init(c"thermal_screen")?;
        USB_SAMPLE_LOCK.init(c"thermal_usb_sample")?;
        // After the last step that can fail, so that a failed init leaves no provider behind;
        // before the screen work, which subscribes to the panel.
        #[cfg(CONFIG_LUNAR_CORE_STATE)]
        register_display();
        locked(|state| {
            if !cfg!(MODULE) {
                state.retries = 120;
            }
        });
        let screen = Queue::new(c"screen_state_wq", 0x6000a, 1)
            .and_then(|queue| DelayedWork::new(ScreenWork, Some(queue)))
            .ok();
        if let Some(work) = &screen {
            work.schedule(1250);
        }
        let cpus_ready = locked(init_cpus);
        let sensor =
            Node::by_name(c"thermal-message").and_then(|node| node.string(c"board-sensor").ok());
        if let Some(value) = &sensor {
            pr_info!(
                "of_parse_thermal_message board sensor: {}\n",
                lunar::str::display(value)
            );
        } else {
            pr_err!("mi_thermal_interface_init:Thermal: Can not parse thermal message node, return -22\n");
        }
        locked(|state| state.sensor = sensor);
        files_init();
        let usb = DelayedWork::new(UsbWork, None)
            .and_then(|work| Arc::new(work, GFP_KERNEL).map_err(|_| ENOMEM))
            .ok();
        let notifier = usb.as_ref().and_then(|work| {
            match lunar::notifier::SupplyNotifier::new(UsbObserver(work.clone())) {
                Ok(notifier) => Some(notifier),
                Err(error) => {
                    pr_err!(
                        "usb online notifier registration error. return: {}\n",
                        error.to_errno()
                    );
                    None
                }
            }
        });
        let retry = DelayedWork::new(
            RetryWork {
                left: AtomicU32::new(LATE_INIT_RETRIES),
            },
            None,
        )
        .ok();
        if !cfg!(MODULE) && (!cpus_ready || !devices_ready()) {
            if let Some(work) = &retry {
                work.schedule(1250);
            }
        }
        // HyperOS 3 module: without a registered thermal zone there is no class for the files yet.
        #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
        if !devices_ready() {
            if let Some(work) = &retry {
                work.schedule(1250);
            }
        }
        Ok(Self {
            retry,
            notifier,
            usb,
            screen,
        })
    }
}

impl Drop for ThermalInterface {
    fn drop(&mut self) {
        drop(self.retry.take());
        drop(self.notifier.take());
        drop(self.usb.take());
        drop(self.screen.take());
        let registration = locked(|state| {
            if state.panel.is_none() || (state.panel_attempted && state.registration.is_none()) {
                pr_err!("mi_thermal_interface_exit:prim_panel_event_notifier_unregister falt\n");
            }
            state.registration.take()
        });
        drop(registration);
        #[cfg(CONFIG_LUNAR_CORE_STATE)]
        drop(
            SCREEN_LOCK
                .lock()
                .expect("screen mutex initialized")
                .display
                .take(),
        );
        files_exit();
        locked(|state| {
            for cpu in &mut state.cpus {
                *cpu = None;
            }
            state.sensor = None;
            state.panel = None;
        });
    }
}

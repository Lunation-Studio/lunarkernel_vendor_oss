// SPDX-License-Identifier: GPL-2.0-only

//! Country gating and SAR GPIO event policy.

#![deny(unsafe_code)]

use lunar::device::Core;

use lunar::gpio::{
    Input,
    Line, //
};

use lunar::of::DeviceNode;

use lunar::prelude::*;

use lunar::sync::{
    Arc,
    StaticMutex, //
};

use lunar::wake_irq::{
    self,
    Awake,
    Threaded,
    Wakeup, //
};

use lunar::workqueue::{
    DelayedWork,
    DelayedWorkFn,
    WorkContext, //
};

use lunar::{
    driver,
    irq::IrqReturn,
    of,
    platform,
    time, //
};

#[cfg(not(MODULE))]
use lunar::notifier::{
    LiveModule,
    ModuleNotifier,
    ModuleObserver, //
};

mod ffi;

lunar::module! {
    type: WifiGpio,
    name: "xiaomi_wifi_gpio",
    description: "Wifi Gpio Testing Driver for Xiaomi Corporation",
    license: "GPL v2",
}

const DRIVER_NAME: &CStr = c"xiaomi_wifi_gpio";

type Registration = Pin<KBox<driver::Registration<platform::Adapter<BoundData>>>>;

const OF_TABLE: lunar::device_id::IdArray<of::DeviceId, (), 1> =
    lunar::device_id::IdArray::new([(of::device_id(c"xiaomi,xiaomi-wifi"), ())]);

struct Driver {
    _platform: Option<Registration>,
    _family: ffi::Family,
}

impl Driver {
    fn register(module: &'static ThisModule) -> Result<Self> {
        let family = ffi::Family::new(module)?;
        let platform = driver::Registration::register(DRIVER_NAME, module)?;
        Ok(Self {
            _platform: Some(platform),
            _family: family,
        })
    }
}

#[cfg(MODULE)]
impl Drop for Driver {
    fn drop(&mut self) {
        drop(self._platform.take());
        report(0);
    }
}

#[cfg(not(MODULE))]
struct HwidReady(DelayedWork<Register>);

#[cfg(not(MODULE))]
impl ModuleObserver for HwidReady {
    fn live(&self) {}

    fn live_module(&self, module: &LiveModule) {
        if module.name().to_bytes() != b"hwid" {
            return;
        }
        if let Some(value) = module.uint_parameter(c"hwid_value") {
            if enabled(value >> 20) && module.retain_permanently() {
                self.0.schedule(0);
            }
        }
    }
}

#[cfg(not(MODULE))]
struct Register(&'static ThisModule);

#[cfg(not(MODULE))]
impl DelayedWorkFn for Register {
    fn run(&self, _: &WorkContext<'_>) {
        let result = ACTIVE.lock().and_then(|mut active| {
            *active = Some(Driver::register(self.0)?);
            Ok(())
        });
        if let Err(error) = result {
            pr_err!("registration failed: {}\n", error.to_errno());
        }
    }
}

struct Radio(Line<Input>);

impl Radio {
    fn report(&self) -> i32 {
        report(self.0.get_raw_cansleep().unwrap_or_else(Error::to_errno))
    }
}

struct ActiveRadio {
    awake: Option<Awake>,
    wake: Wakeup,
    radio: Arc<Radio>,
}

struct Debounce(Arc<Radio>);

impl DelayedWorkFn for Debounce {
    fn run(&self, context: &WorkContext<'_>) {
        if let Ok(mut sar) = SAR.lock() {
            if let Some(active) = sar.as_mut() {
                if Arc::ptr_eq(&active.radio, &self.0) && !context.is_pending() {
                    self.0.report();
                    drop(active.awake.take());
                }
            }
        }
    }
}

struct Interrupt {
    radio: Arc<Radio>,
    work: Arc<DelayedWork<Debounce>>,
    delay: time::Jiffies,
}

impl wake_irq::Handler for Interrupt {
    fn handle(&self) -> IrqReturn {
        if let Ok(mut sar) = SAR.lock() {
            if let Some(active) = sar.as_mut() {
                if Arc::ptr_eq(&active.radio, &self.radio) {
                    if active.awake.is_none() {
                        active.awake = active.wake.stay_awake();
                    }
                    self.work.reschedule(self.delay);
                }
            }
        }
        IrqReturn::Handled
    }
}

struct BoundData {
    published: bool,
    irq: Option<Threaded<Interrupt>>,
    work: Option<Arc<DelayedWork<Debounce>>>,
}

impl Drop for BoundData {
    fn drop(&mut self) {
        let active = if self.published {
            SAR.lock().ok().and_then(|mut sar| sar.take())
        } else {
            None
        };
        drop(self.irq.take());
        drop(self.work.take());
        drop(active);
    }
}

impl platform::Driver for BoundData {
    type IdInfo = ();

    const OF_ID_TABLE: Option<of::IdTable<()>> = Some(&OF_TABLE);

    fn probe(pdev: &platform::Device<Core>, _: Option<&()>) -> Result<Pin<KBox<Self>>> {
        let dev = pdev.as_ref();
        let node = DeviceNode::of_device(dev).ok_or(ENOENT)?;
        let delay = time::msecs_to_jiffies(node.u32(c"debounce-time").unwrap_or(50));
        let gpio = Line::request_named_managed(dev, &node, c"gpio", 0)?
            .0
            .into_input()?;
        let irq = gpio.irq()?;
        let radio = Arc::new(Radio(gpio), GFP_KERNEL)?;
        let work = Arc::new(DelayedWork::new(Debounce(radio.clone()), None)?, GFP_KERNEL)?;
        let mut bound = KBox::new(
            Self {
                published: false,
                irq: None,
                work: Some(work.clone()),
            },
            GFP_KERNEL,
        )?;
        let wake = Wakeup::new(dev)?;
        let mut irq = Threaded::new(
            irq,
            wake_irq::Flags::RISING | wake_irq::Flags::FALLING,
            DRIVER_NAME,
            Interrupt {
                radio: radio.clone(),
                work,
                delay,
            },
        )
        .map_err(|_| EBUSY)?;
        irq.attach_wake(&wake)?;
        bound.irq = Some(irq);
        {
            let mut active = SAR.lock()?;
            if active.is_some() {
                return Err(EBUSY);
            }
            *active = Some(ActiveRadio {
                awake: None,
                wake,
                radio,
            });
            bound.published = true;
        }
        Ok(KBox::into_pin(bound))
    }
}

#[cfg(not(MODULE))]
static ACTIVE: StaticMutex<Option<Driver>> = StaticMutex::new(None);

static SAR: StaticMutex<Option<ActiveRadio>> = StaticMutex::new(None);

fn enabled(country: u32) -> bool {
    if country != 0 {
        pr_info!("wifi_gpio_driver_init not cn devices, not init\n");
    }
    country == 0
}

fn report(level: i32) -> i32 {
    match level {
        0 | 1 => ffi::multicast(level as u32),
        error if error < 0 => error,
        _ => EIO.to_errno(),
    }
}

fn sample() -> i32 {
    match SAR.lock() {
        Ok(active) => active
            .as_ref()
            .map_or(ENODEV.to_errno(), |state| state.radio.report()),
        Err(error) => error.to_errno(),
    }
}

struct WifiGpio {
    #[cfg(MODULE)]
    _active: Option<Driver>,
    #[cfg(not(MODULE))]
    _notifier: ModuleNotifier<HwidReady>,
}

impl Module for WifiGpio {
    fn init(module: &'static ThisModule) -> Result<Self> {
        SAR.init(c"sar_lock")?;
        #[cfg(MODULE)]
        let active = if enabled(ffi::country()) {
            Some(Driver::register(module)?)
        } else {
            None
        };
        #[cfg(not(MODULE))]
        ACTIVE.init(c"wifi_gpio_driver_lock")?;
        Ok(Self {
            #[cfg(MODULE)]
            _active: active,
            #[cfg(not(MODULE))]
            _notifier: ModuleNotifier::new(HwidReady(DelayedWork::new(Register(module), None)?))?,
        })
    }
}

// SPDX-License-Identifier: GPL-2.0-only

//! ST VL53L5/L8 ranging control through the Xiaomi stock misc device.

#![deny(unsafe_code)]

mod abi;
mod ffi;
mod firmware;
mod power;
mod protocol;
mod transport;

use crate::{
    ffi::Bus,
    power::Rails,
    protocol::{
        DEVICE_ID,
        REV_L5,
        REV_L8, //
    },
    transport::Wire, //
};
use core::{
    num::NonZeroU16,
    sync::atomic::{
        AtomicBool,
        AtomicI32,
        Ordering, //
    }, //
};
use lunar::{
    dma::{
        self,
        DmaBuffer, //
    },
    driver::{
        ProbeError,
        Registration, //
    },
    gpio::Line,
    i2c,
    irq::IrqReturn,
    miscdevice::{
        Ioctl,
        Registration as MiscRegistration,
        UserArg, //
    },
    of::DeviceNode,
    pr_raw,
    prelude::*,
    spi,
    str::CString,
    sync::{
        new_mutex,
        Arc,
        Mutex,
        StaticMutex,
        StaticRwsem,
        WaitQueue, //
    },
    time::{
        Instant,
        Monotonic, //
    },
    wake_irq::{
        self,
        Threaded, //
    },
    workqueue::Queue, //
};

const NAME: &CStr = c_str!("stmvl53l5");
static PROBE: StaticMutex<()> = StaticMutex::new(());
static ACTIVE: StaticMutex<Option<Arc<State>>> = StaticMutex::new(None);
static LIFETIME: StaticRwsem = StaticRwsem::new();

fn active() -> Option<Arc<State>> {
    ACTIVE.lock().ok()?.as_ref().cloned()
}

fn signed(status: i32) -> Result<i32, i32> {
    if status < 0 {
        Err(status)
    } else {
        Ok(status)
    }
}

fn log_error(name: &str, status: i32) -> i32 {
    if status < 0 {
        pr_raw!(err, "{}: Error {}", name, status);
    }
    status
}

type I2cRegistration = Pin<KBox<Registration<i2c::Adapter<ffi::I2c>>>>;
type SpiRegistration = Pin<KBox<Registration<spi::Adapter<ffi::Spi>>>>;

struct TofModule {
    spi: Option<SpiRegistration>,
    i2c: Option<I2cRegistration>,
}

lunar::module! {
    type: TofModule,
    name: "stmvl53l5",
    description: "ST VL53L5 bare time-of-flight sensor driver",
    license: "GPL",
}

impl Module for TofModule {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let name = "stmvl53l5_module_init";
        pr_raw!(info, "{}: module init", name);
        PROBE.init(c_str!("stmvl53l5_probe"))?;
        ACTIVE.init(c_str!("stmvl53l5_active"))?;
        LIFETIME.init(c_str!("stmvl53l5_lifetime"))?;
        let i2c = KBox::pin_init(Registration::new(NAME, module), GFP_KERNEL).inspect_err(
            |err: &Error| {
                pr_raw!(err, "{}: could not add i2c driver", name);
                log_error(name, err.to_errno());
            },
        )?;
        let spi = KBox::pin_init(Registration::new(NAME, module), GFP_KERNEL).inspect_err(
            |err: &Error| {
                pr_raw!(
                    err,
                    "{}: Error registering spi driver {}",
                    name,
                    err.to_errno()
                );
                log_error(name, err.to_errno());
            },
        )?;
        Ok(Self {
            spi: Some(spi),
            i2c: Some(i2c),
        })
    }
}

impl Drop for TofModule {
    fn drop(&mut self) {
        let name = "stmvl53l5_module_exit";
        pr_raw!(info, "{}: module exit", name);
        if active().is_some() {
            pr_raw!(info, "{}: deregister device", name);
        }
        pr_raw!(info, "{}: unregister SPI", name);
        drop(self.spi.take());
        pr_raw!(info, "{}: delete I2C", name);
        drop(self.i2c.take());
        pr_raw!(info, "{}: delete workqueue!", name);
    }
}

struct Sensor {
    wire: Wire,
    rails: Option<Rails>,
    device_id: u8,
    booted: bool,
    firmware_loaded: bool,
    ui_status: [u8; 2],
    power_state: u32,
    gpio_owned: bool,
    firmware_name: Option<CString>,
    fw_status: i32,
}

impl Sensor {
    fn new(bus: Bus, rails: Option<Rails>) -> Result<KBox<Self>> {
        dma::boxed(Self {
            wire: Wire::new(bus)?,
            rails,
            device_id: 0,
            booted: false,
            firmware_loaded: false,
            ui_status: [0; 2],
            power_state: power::HP,
            gpio_owned: false,
            firmware_name: None,
            fw_status: 0,
        })
    }

    fn read_ids(&mut self) -> i32 {
        let mut id = [self.device_id];
        let mut rev = [self.wire.revision];
        let ret = self.wire.read_bytes(0, &mut id);
        self.device_id = id[0];
        if ret < 0 {
            return ret;
        }
        let ret = self.wire.read_bytes(1, &mut rev);
        self.wire.revision = rev[0];
        ret
    }

    fn identify(&mut self) -> Result {
        let name = "_stmvl53l5_read_device_id";
        let status = (|| {
            signed(self.wire.page(0))?;
            signed(self.read_ids())?;
            if self.device_id != DEVICE_ID || !matches!(self.wire.revision, REV_L5 | REV_L8) {
                pr_raw!(
                    err,
                    "{}: Error. Invalid revision id : 0x{:X}",
                    name,
                    self.wire.revision
                );
                return Err(-100);
            }
            pr_raw!(
                info,
                "{}: device_id : 0x{:X}. revision_id : 0x{:X}",
                name,
                self.device_id,
                self.wire.revision
            );
            Ok(())
        })();
        status.map_err(|status| Error::from_errno(log_error(name, status)))
    }

    fn load_and_idle(&mut self) -> i32 {
        let name = "stmvl53l5_load_fimware";
        let status = self.check_rom();
        if status < 0 {
            return log_error(name, status);
        }
        self.firmware_loaded = self.load_fw() >= 0;
        let status = self.set_power_mode(power::LP);
        if status >= 0 {
            pr_raw!(info, "{}: device set to power state: Low power idle", name);
        }
        log_error(name, status)
    }

    fn retry_on_open(&mut self) {
        if self.firmware_loaded || self.fw_status != ENOENT.to_errno() {
            return;
        }
        let name = "stmvl53l5_retry_firmware";
        if let Some(firmware) = &self.firmware_name {
            pr_raw!(
                info,
                "{}: firmware missing at probe, loading {} again",
                name,
                &**firmware
            );
        }
        self.disable_power();
        if self.enable_power().is_err() {
            pr_raw!(err, "{}: power on failed", name);
            return;
        }
        self.load_and_idle();
    }
}

#[pin_data]
struct State {
    #[pin]
    sensor: Mutex<KBox<Sensor>>,
    #[pin]
    irq_wait: WaitQueue,
    ready: AtomicBool,
    force_wakeup: AtomicBool,
    stopping: AtomicBool,
    last_error: AtomicI32,
}

impl State {
    fn new(sensor: KBox<Sensor>) -> Result<Arc<Self>> {
        Arc::pin_init(
            pin_init!(Self {
                sensor <- new_mutex!(sensor),
                irq_wait <- WaitQueue::new(c_str!("stmvl53l5_irq"), lunar::sync::static_lock_class!()),
                ready: AtomicBool::new(false),
                force_wakeup: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
                last_error: AtomicI32::new(0),
            }),
            GFP_KERNEL,
        )
    }

    fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    fn firmware_work(&self) {
        if self.is_stopping() {
            return;
        }
        let name = "stmvl53l5_wq_func";
        let mut sensor = self.sensor.lock();
        let mut status = sensor.load_and_idle();
        for _ in 0..3 {
            if status == 0 {
                break;
            }
            sensor.disable_power();
            let _ = sensor.enable_power();
            status = sensor.load_and_idle();
        }
        if status != 0 {
            sensor.disable_power();
            pr_raw!(err, "{}: Error {}", name, status);
        }
        pr_raw!(info, "{}: wq excecute success!", name);
    }

    fn wait_for_irq(&self) -> i32 {
        let name = "_stmvl53l5_ioctl_wait_for_interrupt";
        {
            let sensor = self.sensor.lock();
            if !sensor.gpio_owned {
                return -300;
            }
            let status = require_firmware(&sensor, name);
            if status != 0 {
                return log_error(name, status);
            }
        }
        self.force_wakeup.store(false, Ordering::Release);
        let wait = self
            .irq_wait
            .wait_interruptible(|| self.ready.load(Ordering::Acquire) || self.is_stopping());
        let force = self.force_wakeup.load(Ordering::Acquire);
        let status = if wait.is_err() || force || self.is_stopping() {
            pr_raw!(
                err,
                "{}: status = {}, force_wakeup flag = {}",
                name,
                wait.err().map_or(0, |err| err.to_errno()),
                u8::from(force)
            );
            self.force_wakeup.store(false, Ordering::Release);
            EINTR.to_errno()
        } else {
            0
        };
        self.ready.store(false, Ordering::Release);
        log_error(name, status)
    }
}

struct IrqHandler(Arc<State>);

impl wake_irq::Handler for IrqHandler {
    fn handle(&self) -> IrqReturn {
        self.0.ready.store(true, Ordering::Release);
        self.0.irq_wait.wake_up();
        IrqReturn::Handled
    }
}

pub(crate) struct Binding(Option<Resources>);

struct Resources {
    state: Arc<State>,
    misc: Option<MiscRegistration<FileOps>>,
    work: Option<Queue>,
    irq: Option<Threaded<IrqHandler>>,
    published: bool,
}

impl Binding {
    pub(crate) fn mark_stopping(&self) {
        if let Some(resources) = &self.0 {
            resources.state.stopping.store(true, Ordering::Release);
        }
    }

    pub(crate) fn probe(bus: Bus, mut spi: Option<spi::Probe<'_>>) -> Result<Self, ProbeError> {
        let start = Instant::<Monotonic>::now();
        let _probe = PROBE.lock()?;
        if active().is_some() {
            return Err(EBUSY.into());
        }
        let name = if spi.is_some() {
            "stmvl53l5_spi_probe"
        } else {
            "stmvl53l5_i2c_probe"
        };
        let rails = if spi.is_some() {
            pr_raw!(err, "vl53l5 probing spi");
            match Rails::enable(bus.device()) {
                Ok(rails) => Some(rails),
                Err(_) => {
                    pr_raw!(err, "stmvl53l5: Error. Could not enable power, return -1\n");
                    return Err(ProbeError::Rejected(NonZeroU16::MIN));
                }
            }
        } else {
            pr_raw!(info, "{}: probing i2c", name);
            None
        };
        let sensor = Sensor::new(bus, rails).inspect_err(|_| {
            pr_raw!(err, "{}: Failed to allocate memory", name);
        })?;
        let state = State::new(sensor)?;
        let mut resources = Resources {
            state,
            misc: None,
            work: None,
            irq: None,
            published: false,
        };
        {
            let mut sensor = resources.state.sensor.lock();
            if let Some(node) = sensor.wire.bus.device().fwnode() {
                let cpha = node.property_present(c_str!("spi-cpha"));
                let cpol = node.property_present(c_str!("spi-cpol"));
                if let Some(spi) = spi.as_mut() {
                    spi.add_mode_flags(u32::from(cpha) | (u32::from(cpol) << 1));
                }
            }
            sensor.identify().inspect_err(|err| {
                log_error(name, err.to_errno());
            })?;
            let (irq, firmware_name) = parse_dt(&sensor, &resources.state).inspect_err(|err| {
                pr_raw!(err, "{}: Failed to parse device tree", name);
                log_error(name, err.to_errno());
            })?;
            sensor.gpio_owned = irq.is_some();
            sensor.firmware_name = firmware_name;
            resources.irq = irq;
        }
        *ACTIVE.lock()? = Some(resources.state.clone());
        resources.published = true;
        resources.misc = Some(DEVICE.register_mode(NAME, 0o444).inspect_err(|err| {
            pr_raw!(err, "{}: Failed to create misc device", name);
            log_error(name, err.to_errno());
        })?);
        if spi.is_some() {
            let state = resources.state.clone();
            let queue = Queue::legacy_per_cpu(c_str!("load_fw_wq")).and_then(|queue| {
                queue.spawn(GFP_KERNEL, move || state.firmware_work())?;
                Ok(queue)
            });
            match queue {
                Ok(queue) => {
                    resources.work = Some(queue);
                    pr_raw!(info, "{}: load_firmware by spi!", name);
                    pr_raw!(
                        err,
                        "{}: spi load_firmware took {} msecs\n",
                        name,
                        start.elapsed().as_millis()
                    );
                }
                Err(_) => pr_raw!(info, "{}: create workqueue to load firmware failed!", name),
            }
        } else {
            let status = resources.state.sensor.lock().load_and_idle();
            if status < 0 {
                return Err(Error::from_errno(log_error(name, status)).into());
            }
            if let Some(rejected) = NonZeroU16::new(status as u16) {
                return Err(ProbeError::Rejected(rejected));
            }
        }
        Ok(Self(Some(resources)))
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        let _probe = PROBE
            .lock()
            .expect("probe mutex initialized before bus registration");
        drop(self.0.take());
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        self.state.stopping.store(true, Ordering::Release);
        drop(self.misc.take());
        self.state.force_wakeup.store(true, Ordering::Release);
        self.state.ready.store(true, Ordering::Release);
        self.state.irq_wait.wake_up();
        drop(self.work.take());
        drop(self.irq.take());
        if self.published {
            let _users = LIFETIME.write().expect("module lifetime lock initialized");
            *ACTIVE.lock().expect("active slot initialized") = None;
            self.state.sensor.lock().disable_power();
        }
    }
}

type IrqRegistration = Threaded<IrqHandler>;

fn parse_dt(
    sensor: &Sensor,
    state: &Arc<State>,
) -> Result<(Option<IrqRegistration>, Option<CString>)> {
    let name = "stmvl53l5_parse_dt_special";
    let dev = sensor.wire.bus.device();
    let number = DeviceNode::of_device(dev)
        .and_then(|node| Line::named_number(&node, c_str!("stm,interrupt"), 0).ok());
    let l8 = sensor.wire.revision == REV_L8;
    let irq = match number.filter(|number| l8 && *number <= 511) {
        Some(number) => {
            let line = Line::request_number(number, c_str!("vl53l5_intr_gpio"))
                .and_then(|line| {
                    line.into_input().inspect_err(|err| {
                        pr_raw!(
                            err,
                            "stmvl53l5_get_gpio: fail to configure gpio({})",
                            number
                        );
                        log_error("stmvl53l5_get_gpio", err.to_errno());
                    })
                })
                .inspect_err(|err| {
                    pr_raw!(err, "{}: Failed to acquire INTR GPIO({})", name, number);
                    log_error(name, err.to_errno());
                })?;
            let mut irq_number = -1;
            let irq = line
                .irq()
                .and_then(|irq| {
                    irq_number = irq.number() as i32;
                    Threaded::new(
                        irq,
                        wake_irq::Flags::FALLING,
                        c_str!("st_tof_sensor"),
                        IrqHandler(state.clone()),
                    )
                })
                .map_err(|err| {
                    if irq_number < 0 {
                        irq_number = err.to_errno();
                    }
                    pr_raw!(
                        err,
                        "{}: Failed to Reg handler gpio {}, irq {}",
                        name,
                        number,
                        irq_number
                    );
                    log_error(name, EPERM.to_errno());
                    EPERM
                })?;
            pr_raw!(
                info,
                "{}: Register handler gpio {}, irq {}",
                name,
                number,
                irq_number
            );
            Some(irq)
        }
        None => None,
    };
    let property = if l8 {
        c_str!("stm,l8_firmware_name")
    } else {
        c_str!("stm,l5_firmware_name")
    };
    let firmware = dev
        .fwnode()
        .and_then(|node| node.property_read::<CString>(property).optional());
    Ok((irq, firmware))
}

struct FileOps;

lunar::miscdevice!(
    static DEVICE: FileOps = &FileOps;
);

impl Ioctl for FileOps {
    fn open(&self) -> Result {
        let _live = LIFETIME.read()?;
        if let Some(state) = active().filter(|state| !state.is_stopping()) {
            state.sensor.lock().retry_on_open();
        }
        Ok(())
    }

    fn ioctl(&self, command: u32, arg: UserArg) -> c_long {
        let Ok(_live) = LIFETIME.read() else {
            return ENODEV.to_errno() as _;
        };
        let Some(state) = active().filter(|state| !state.is_stopping()) else {
            return ENODEV.to_errno() as _;
        };
        let status = if command == abi::WAIT_IRQ {
            state.wait_for_irq()
        } else {
            ioctl_locked(&mut state.sensor.lock(), &state, command, arg)
        };
        let _ = state
            .last_error
            .compare_exchange(0, status, Ordering::AcqRel, Ordering::Acquire);
        log_error("stmvl53l5_ioctl", status) as _
    }
}

fn require_firmware(sensor: &Sensor, name: &str) -> i32 {
    if sensor.firmware_loaded {
        return 0;
    }
    pr_raw!(err, "{}: Firmware not loaded", name);
    -301
}

fn comms(sensor: &mut Sensor, arg: UserArg, read: bool) -> i32 {
    let name = if read {
        "_stmvl53l5_ioctl_read"
    } else {
        "_stmvl53l5_ioctl_write"
    };
    let status = require_firmware(sensor, name);
    if status != 0 {
        return log_error(name, status);
    }
    let mut bytes = [0; 16];
    // The ABI treats unsigned uaccess residuals as success on both input copies.
    arg.read_partial(&mut bytes);
    let comms = abi::Comms::decode(bytes);
    let len = usize::from(comms.len);
    let mut buffer = match DmaBuffer::zeroed(len) {
        Ok(buffer) => buffer,
        Err(err) => {
            pr_raw!(err, "{}: Failed to allocate memory", name);
            return log_error(name, err.to_errno());
        }
    };
    let address = UserArg::from_value(comms.buffer as usize);
    let status = if read {
        let status = sensor.wire.read(comms.index, &mut buffer, len);
        if status < 0 {
            status
        } else {
            address.write_partial(buffer.as_slice()) as i32
        }
    } else {
        address.read_partial(buffer.as_mut_slice());
        sensor.wire.write(comms.index, &buffer, 0..len)
    };
    log_error(name, status)
}

fn power_ioctl(sensor: &mut Sensor, arg: UserArg) -> i32 {
    let name = "_stmvl53l5_ioctl_power";
    pr_raw!(err, "stmvl53l5_ioctl: vl53l5 enter stmvl53l5_ioctl_power!");
    let status = (|| {
        signed(require_firmware(sensor, name))?;
        let mut bytes = [0; 8];
        arg.read_partial(&mut bytes);
        let mut power = abi::Power::decode(bytes);
        power.previous = sensor.power_state;
        signed(sensor.set_power_mode(power.requested))?;
        pr_raw!(
            info,
            "{}: setting power mode ({}) from ({})",
            name,
            power::power_name(power.requested),
            power::power_name(power.previous)
        );
        Ok(arg.write_partial(&power.encode()) as i32)
    })()
    .unwrap_or_else(|status| log_error(name, status));
    pr_raw!(err, "{}: Error {}", name, status);
    status
}

fn ioctl_locked(sensor: &mut Sensor, state: &State, command: u32, arg: UserArg) -> i32 {
    match command {
        abi::WRITE => comms(sensor, arg, false),
        abi::READ => comms(sensor, arg, true),
        abi::ROM_BOOT => {
            let status = sensor.check_rom();
            if status < 0 {
                return log_error("_stmvl53l5_ioctl_rom_boot", status);
            }
            let data = abi::Boot {
                revision: sensor.wire.revision,
                booted: u8::from(sensor.booted),
            };
            arg.write_partial(&data.encode()) as i32
        }
        abi::FW_LOAD => {
            let status = sensor.load_fw();
            sensor.firmware_loaded = status >= 0;
            log_error("_stmvl53l5_ioctl_fw_load", status)
        }
        abi::POWER => power_ioctl(sensor, arg),
        abi::VERSION => arg.write_partial(&abi::Version::STOCK.encode()) as i32,
        abi::GET_ERROR => {
            arg.write_partial(&state.last_error.load(Ordering::Acquire).to_le_bytes()) as i32
        }
        abi::IRQ_OWNED => arg.write_partial(&[u8::from(sensor.gpio_owned)]) as i32,
        abi::SET_SPEED => {
            let mut bytes = [0; 4];
            let residual = arg.read_partial(&mut bytes);
            sensor.wire.speed = u32::from_le_bytes(bytes);
            residual as i32
        }
        abi::GET_REVID => arg.write_partial(&[sensor.wire.revision]) as i32,
        _ => EINVAL.to_errno(),
    }
}

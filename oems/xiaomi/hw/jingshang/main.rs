// SPDX-License-Identifier: GPL-2.0-only

//! Jingshang GPIO, power, and ioctl policy.

#![forbid(unsafe_code)]

use lunar::chrdev::{
    self,
    AsyncChange,
    Fasync,
    FileOps,
    IoctlArg, //
};
use lunar::device::Core;
use lunar::error::to_result;
use lunar::gpio::{
    Input,
    Line, //
};
use lunar::of::DeviceNode;
use lunar::prelude::*;
use lunar::regulator::Consumer;
use lunar::sync::{
    new_mutex,
    Arc,
    Mutex, //
};
use lunar::sysfs::{
    DeviceGroup,
    KObj,
    SysfsBuf, //
};
use lunar::wake_irq::{
    self,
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

lunar::module! {
    type: Jingshang,
    name: "gpio_jingshang",
    description: "Driver for jingshang GPIO control",
    license: "GPL v2",
}

const BP_SLEEP_AP: usize = 0;

const AP_SLEEP_BP: usize = 1;
const RESET: usize = 2;
const SAT_1P8_EN: usize = 5;
const UART_EN: usize = 6;
const POWER_1P1: usize = 7;
const POWER_3P3: usize = 8;
const NAME: &CStr = c"tt_chip";

struct Hardware {
    input: Line<Input>,
    outputs: [Line; 6],
    power: [Consumer; 2],
}

impl Hardware {
    fn level(&self, index: usize) -> i32 {
        let value = match index {
            BP_SLEEP_AP => self.input.get_raw_cansleep(),
            1..=UART_EN => self.outputs[index - 1].get_raw_cansleep(),
            _ => Err(ENODEV),
        };
        value.unwrap_or_else(Error::to_errno)
    }

    fn direction(&mut self, index: usize, value: i32) -> Result {
        self.outputs[index - 1].configure_output_raw(value)
    }
}

struct Inner {
    hardware: Option<Hardware>,
    online: bool,
    sampled: i32,
}

#[pin_data]
struct State {
    #[pin]
    inner: Mutex<Inner>,
    fasync: Fasync,
}

impl FileOps for State {
    fn open(&self) -> Result {
        self.inner.lock().online.then_some(()).ok_or(ENODEV)
    }

    fn ioctl(&self, command: u32, arg: &IoctlArg) -> Result<i32> {
        let mut inner = self.inner.lock();
        if !inner.online {
            return Err(ENODEV);
        }
        ioctl(inner.hardware.as_mut().ok_or(ENODEV)?, command, arg)
    }

    fn fasync(&self, change: AsyncChange<'_>) -> Result<i32> {
        let inner = self.inner.lock();
        if change.enabling() && !inner.online {
            return Err(ENODEV);
        }
        change.apply()
    }
}

struct Debounce {
    state: Arc<State>,
    parent: KObj,
}

impl DelayedWorkFn for Debounce {
    fn run(&self, context: &WorkContext<'_>) {
        let inner = self.state.inner.lock();
        if !inner.online || context.is_pending() {
            return;
        }
        if let Some(hardware) = &inner.hardware {
            let level = hardware.level(BP_SLEEP_AP);
            if level == inner.sampled {
                let status = match level {
                    0 => c"STATUS=0",
                    1 => c"STATUS=1",
                    _ => return,
                };
                let _ = self.parent.change(status);
            }
        }
    }
}

struct Interrupt {
    state: Arc<State>,
    work: Arc<DelayedWork<Debounce>>,
    delay: time::Jiffies,
}

impl wake_irq::Handler for Interrupt {
    fn handle(&self) -> IrqReturn {
        let mut inner = self.state.inner.lock();
        if inner.online {
            inner.sampled = inner
                .hardware
                .as_ref()
                .map_or(ENODEV.to_errno(), |hw| hw.level(BP_SLEEP_AP));
            self.state
                .fasync
                .signal(lunar::bindings::SIGUSR2, chrdev::Band::Input);
            self.work.reschedule(self.delay);
        }
        IrqReturn::Handled
    }
}

struct BoundData {
    state: Arc<State>,
    character: Option<chrdev::Registration<State>>,
    attrs: Option<DeviceGroup<Attrs>>,
    wake: Option<Wakeup>,
    irq: Option<Threaded<Interrupt>>,
    work: Option<Arc<DelayedWork<Debounce>>>,
}

impl Drop for BoundData {
    fn drop(&mut self) {
        self.state.inner.lock().online = false;
        drop(self.irq.take());
        drop(self.work.take());
        drop(self.wake.take());
        drop(self.attrs.take());
        drop(self.character.take());
        drop(self.state.inner.lock().hardware.take());
    }
}

impl platform::Driver for BoundData {
    type IdInfo = ();

    const OF_ID_TABLE: Option<of::IdTable<()>> = Some(&OF_TABLE);

    fn probe(pdev: &platform::Device<Core>, _: Option<&()>) -> Result<Pin<KBox<Self>>> {
        let dev = pdev.as_ref();
        let node = DeviceNode::of_device(dev).ok_or(ENOENT)?;
        let delay = time::msecs_to_jiffies(node.u32(c"debounce-time").unwrap_or(5));
        let state = Arc::try_pin_init(
            try_pin_init!(State {
            inner <- new_mutex!(Inner { hardware: None, online: false, sampled: 0 }),
            fasync: Fasync::new()?,
        } ? Error),
            GFP_KERNEL,
        )?;
        let work = Arc::new(
            DelayedWork::new(
                Debounce {
                    state: state.clone(),
                    parent: KObj::of_device(dev),
                },
                None,
            )?,
            GFP_KERNEL,
        )?;
        let mut data = KBox::new(
            Self {
                state: state.clone(),
                character: None,
                attrs: None,
                wake: None,
                irq: None,
                work: Some(work.clone()),
            },
            GFP_KERNEL,
        )?;
        let input = Line::request_named_managed(dev, &node, GPIOS[0], 0)?.0;
        let request = |index: usize| -> Result<Line> {
            let mut line = Line::request_named_managed(dev, &node, GPIOS[index], 0)?.0;
            if (3..=4).contains(&index) {
                line.configure_output_raw(1)?;
            }
            Ok(line)
        };
        let outputs = [
            request(1)?,
            request(2)?,
            request(3)?,
            request(4)?,
            request(5)?,
            request(6)?,
        ];
        let rail_1p1 = Consumer::get(dev, c"vdda1p1_vdd")?;
        let rail_3p3 = Consumer::get(dev, c"vdda3p3_vdd")?;
        let input = input.into_input()?;
        let irq = input.irq()?;
        state.inner.lock().hardware = Some(Hardware {
            input,
            outputs,
            power: [rail_1p1, rail_3p3],
        });
        data.character = Some(chrdev::Registration::new(
            NAME,
            state.clone(),
            &FILE_OPS,
            Some(state.fasync.clone()),
        )?);
        data.attrs = Some(DeviceGroup::new_shared(dev, state.clone())?);
        let wake = Wakeup::new(dev)?;
        let mut irq = Threaded::new(
            irq,
            wake_irq::Flags::RISING | wake_irq::Flags::FALLING,
            c"gpio_jingshang",
            Interrupt {
                state: state.clone(),
                work,
                delay,
            },
        )?;
        irq.attach_wake(&wake)?;
        data.wake = Some(wake);
        data.irq = Some(irq);
        state.inner.lock().online = true;
        Ok(KBox::into_pin(data))
    }
}

static GPIOS: [&CStr; 7] = [
    c"gpio-bq-sleep-ap",
    c"gpio-aq-sleep-bp",
    c"gpio-rst",
    c"gpio-sim-ctl0",
    c"gpio-sim-ctl1",
    c"gpio-sat-1p8-en",
    c"gpio-tt-uart-en",
];

fn show(device: &Hardware, index: usize) -> i32 {
    match index {
        POWER_1P1 | POWER_3P3 => device.power[index - POWER_1P1]
            .voltage()
            .unwrap_or_else(Error::to_errno),
        _ => device.level(index),
    }
}

fn store(device: &mut Hardware, index: usize, byte: u8) {
    match (index, byte) {
        (POWER_1P1 | POWER_3P3, _) => {
            let rail = &mut device.power[index - POWER_1P1];
            let _ = if byte == b'1' {
                rail.enable()
            } else {
                rail.disable()
            };
        }
        (1..=UART_EN, b'0' | b'1') => {
            let _ = device.direction(index, i32::from(byte - b'0'));
        }
        _ => (),
    }
}

fn ioctl(device: &mut Hardware, cmd: u32, user: &IoctlArg) -> Result<i32> {
    let arg = || user.user_slice(4);
    let read_int = || arg().reader().read::<i32>();
    let ret = match cmd {
        0xc0047900 | 0xc0047901 => {
            let enable = cmd == 0xc0047900;
            let rail = read_int()?;
            match rail {
                0 | 3 => {
                    let rail = &mut device.power[usize::from(rail == 3)];
                    if enable {
                        rail.enable()?;
                    } else if rail.is_enabled() {
                        rail.disable()?;
                    }
                    0
                }
                1 => {
                    let _ = device.direction(SAT_1P8_EN, enable.into());
                    0
                }
                _ => 0,
            }
        }
        0xc00c7902 => {
            let _ = match read_int()? {
                0 => device.power[0].set_voltage(1_100_000),
                3 => device.power[1].set_voltage(3_300_000),
                _ => Ok(()),
            };
            0
        }
        0xc0087903 | 0xc0047904 | 0xc0047905 => 0,
        0xc0047906 => {
            device.direction(RESET, read_int()?)?;
            0
        }
        0xc0047907 => {
            device.direction(AP_SLEEP_BP, read_int()?)?;
            0
        }
        0xc0087908 => {
            let mut data = [0; 8];
            let (mut reader, mut writer) = user.user_slice(8).reader_writer();
            reader.read_slice(&mut data)?;
            let rail = i32::from_ne_bytes([data[0], data[1], data[2], data[3]]);
            let value = match rail {
                0 => i32::from(device.power[0].is_enabled()),
                1 | 2 => device.level(SAT_1P8_EN),
                3 => i32::from(device.power[1].is_enabled()),
                _ => return Err(EFAULT),
            };
            to_result(value)?;
            data[4] = value as u8;
            writer.write_slice(&data)?;
            0
        }
        0xc0047909 | 0xc004790e => {
            let level = device.level(if cmd == 0xc0047909 {
                BP_SLEEP_AP
            } else {
                AP_SLEEP_BP
            });
            arg().writer().write(&level)?;
            0
        }
        0xc004790a => {
            device.direction(UART_EN, read_int()?)?;
            0
        }
        _ => return Err(EINVAL),
    };
    Ok(ret)
}

fn show_attr(state: &State, index: usize, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let inner = state.inner.lock();
    let value = if inner.online {
        inner.hardware.as_ref().map_or(-1, |hw| show(hw, index))
    } else {
        -1
    };
    output.write_fmt(format_args!("{value}\n"))
}

fn store_attr(state: &State, index: usize, data: &[u8]) -> Result<usize> {
    let mut inner = state.inner.lock();
    if inner.online {
        if let (Some(hardware), Some(&byte)) = (&mut inner.hardware, data.first()) {
            store(hardware, index, byte);
        }
    }
    Ok(data.len())
}

lunar::chrdev_ops! {
    FILE_OPS: State {
        ioctl: true,
        fasync: true,
    },
}

lunar::sysfs! {
    Attrs: State {
        show: show_attr,
        store: store_attr,
        bp_sleep_ap {
            index: 0,
            perm: 0o664,
        },
        ap_sleep_bp {
            index: 1,
            perm: 0o664,
        },
        rst {
            index: 2,
            perm: 0o664,
        },
        sim_ctl0 {
            index: 3,
            perm: 0o664,
        },
        sim_ctl1 {
            index: 4,
            perm: 0o664,
        },
        sat_1p8_en {
            index: 5,
            perm: 0o664,
        },
        tt_uart_en {
            index: 6,
            perm: 0o664,
        },
        pwr_ctl_1p1 {
            index: 7,
            perm: 0o664,
        },
        pwr_ctl_3p3 {
            index: 8,
            perm: 0o664,
        },
    },
}

lunar::of_device_table! {
    OF_TABLE {
        module_table: MODULE_OF_TABLE,
        entries: [
            (of::device_id(c"mdm,gpio-jingshang"), ()),
        ],
    },
}

struct Jingshang {
    _driver: Pin<KBox<driver::Registration<platform::Adapter<BoundData>>>>,
}

impl Module for Jingshang {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _driver: driver::Registration::register(c"gpio-jingshang", module)?,
        })
    }
}

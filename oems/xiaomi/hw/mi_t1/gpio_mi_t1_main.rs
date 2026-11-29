// SPDX-License-Identifier: GPL-2.0-only

//! T1 GPIO mapping and legacy ioctl and proc protocols.

#![forbid(unsafe_code)]

use lunar::chrdev::{
    self,
    FileOps,
    IoctlArg, //
};
use lunar::device::{
    Core,
    Device, //
};
use lunar::gpio::Line;
use lunar::of::DeviceNode;
use lunar::prelude::*;
use lunar::procfs::{
    seq_print,
    ProcFile,
    Root,
    SeqFile, //
};
use lunar::sync::{
    new_mutex,
    Arc,
    Mutex, //
};
use lunar::sysfs::{
    DeviceGroup,
    SysfsBuf, //
};
use lunar::wake_irq::Wakeup;
use lunar::{
    driver,
    of,
    platform,
    platform_pm, //
};

lunar::module! {
    type: MiT1,
    name: "gpio_mi_t1",
    authors: ["LunarKernel Developers"],
    description: "Driver for mi_t1 GPIO control",
    license: "GPL v2",
}

struct MiT1 {
    _driver: Pin<KBox<driver::Registration<platform_pm::Adapter<BoundData>>>>,
}

impl Module for MiT1 {
    fn init(module: &'static ThisModule) -> Result<Self> {
        Ok(Self {
            _driver: KBox::pin_init(
                driver::Registration::new(c_str!("gpio-mi-t1"), module),
                GFP_KERNEL,
            )?,
        })
    }
}

static LEGACY: [&CStr; 4] = [
    c_str!("gpio-satellite-ctl"),
    c_str!("gpio-wwan-wlan-1"),
    c_str!("gpio-wwan-wlan-2"),
    c_str!("gpio-qm13111"),
];

static NUMBERED: [&CStr; 10] = [
    c_str!("mi-t1-gpio-1"),
    c_str!("mi-t1-gpio-2"),
    c_str!("mi-t1-gpio-3"),
    c_str!("mi-t1-gpio-4"),
    c_str!("mi-t1-gpio-5"),
    c_str!("mi-t1-gpio-6"),
    c_str!("mi-t1-gpio-7"),
    c_str!("mi-t1-gpio-8"),
    c_str!("mi-t1-gpio-9"),
    c_str!("mi-t1-gpio-10"),
];

fn configure(node: &DeviceNode<'_>, count: Option<usize>, first: u32) -> Result<Hardware> {
    let properties = match count {
        Some(count) => NUMBERED.get(..count).ok_or(ENOMEM)?,
        None => &LEGACY,
    };
    let mut hardware = Hardware {
        lines: [const { None }; NUMBERED.len()],
        offsets: [0; NUMBERED.len()],
    };
    let mut base = None;
    for (index, property) in properties.iter().enumerate() {
        let (line, number) = Line::request_named(node, property, 0)?;
        let base = *base.get_or_insert(number);
        hardware.lines[index] = Some(line);
        hardware.offsets[index] = number.wrapping_sub(base).wrapping_add(first);
    }
    Ok(hardware)
}

fn set_byte(device: &mut Hardware, index: usize, byte: u8) {
    if matches!(byte, b'0' | b'1') {
        let _ = device.set(index, i32::from(byte - b'0'));
    }
}

fn ioctl(device: &mut Hardware, cmd: u32, arg: &IoctlArg) -> Result<i32> {
    let (set, index) = match cmd {
        0xc0047900..=0xc0047902 => (true, (cmd - 0xc0047900) as usize),
        0xc0047903..=0xc0047905 => (false, (cmd - 0xc0047903) as usize),
        0xc0047906 => (true, 3),
        0xc0047907 => (false, 3),
        _ => return Err(EINVAL),
    };
    if set {
        device.set(index, arg.user_slice(4).reader().read::<i32>()?)?;
    } else {
        arg.user_slice(4).writer().write(&device.get(index))?;
    }
    Ok(0)
}

struct Hardware {
    lines: [Option<Line>; NUMBERED.len()],
    offsets: [u32; NUMBERED.len()],
}

impl Hardware {
    fn get(&self, index: usize) -> i32 {
        self.lines
            .get(index)
            .and_then(Option::as_ref)
            .map_or(-1, |line| {
                line.get_raw_cansleep().unwrap_or_else(Error::to_errno)
            })
    }

    fn set(&mut self, index: usize, value: i32) -> Result {
        self.lines
            .get_mut(index)
            .and_then(Option::as_mut)
            .ok_or(ENODEV)?
            .configure_output_raw(value)
    }
}

struct Inner {
    hardware: Option<Hardware>,
    online: bool,
}

#[pin_data]
struct State {
    #[pin]
    inner: Mutex<Inner>,
    count: usize,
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
}

lunar::chrdev_ops! {
    static LEGACY_OPS: State = chrdev::Ops { ioctl: true, compat_ptr: false, fasync: false, poll: false };
}

lunar::chrdev_ops! {
    static NUMBERED_OPS: State = chrdev::Ops { ioctl: false, compat_ptr: false, fasync: false, poll: false };
}

impl ProcFile for State {
    const WRITE_MAX: usize = NUMBERED.len();

    fn show(&self, seq: &SeqFile) -> Result {
        let inner = self.inner.lock();
        if !inner.online {
            return Err(ENODEV);
        }
        let hardware = inner.hardware.as_ref().ok_or(ENODEV)?;
        seq_print!(seq, "GPIO cout={} : \n", self.count);
        for index in 0..self.count {
            seq_print!(
                seq,
                "GPIO-{} state={} \n",
                hardware.offsets[index] as i32,
                hardware.get(index) as u8
            );
        }
        Ok(())
    }

    fn write_prefix_len(&self, count: usize) -> Option<Result<usize>> {
        Some(if count == 0 {
            Err(EPERM)
        } else {
            Ok(self.count)
        })
    }

    fn write_prefix(&self, config: &[u8], count: usize) -> Result<usize> {
        let mut inner = self.inner.lock();
        if !inner.online {
            return Err(ENODEV);
        }
        let hardware = inner.hardware.as_mut().ok_or(ENODEV)?;
        for (index, &byte) in config.iter().enumerate() {
            set_byte(hardware, index, byte);
        }
        Ok(count)
    }
}

fn show_attr(state: &State, index: usize, output: &mut SysfsBuf<'_>) -> Result<usize> {
    let inner = state.inner.lock();
    let value = if inner.online {
        inner.hardware.as_ref().map_or(-1, |hw| hw.get(index))
    } else {
        -1
    };
    output.write_fmt(format_args!("{value}\n"))
}

fn store_attr(state: &State, index: usize, data: &[u8]) -> Result<usize> {
    let mut inner = state.inner.lock();
    if inner.online {
        if let (Some(hardware), Some(&byte)) = (&mut inner.hardware, data.first()) {
            set_byte(hardware, index, byte);
        }
    }
    Ok(data.len())
}

lunar::kobj_attrs! {
    group Attrs for State via (show_attr, store_attr) {
        satellite_ctl: rw(0),
        wwan_wlan_1: rw(1),
        wwan_wlan_2: rw(2),
        gpio174: rw(3),
    }
}

struct BoundData {
    state: Arc<State>,
    proc: Option<Root>,
    attrs: Option<DeviceGroup<Attrs>>,
    character: Option<chrdev::Registration<State>>,
    wake: Option<Wakeup>,
}

impl Drop for BoundData {
    fn drop(&mut self) {
        self.state.inner.lock().online = false;
        drop(self.proc.take());
        drop(self.attrs.take());
        drop(self.character.take());
        drop(self.wake.take());
        drop(self.state.inner.lock().hardware.take());
    }
}

lunar::of_device_table!(
    OF_TABLE,
    MODULE_OF_TABLE,
    (),
    [(of::DeviceId::new(c_str!("mdm,mi_t1_chip")), ()),]
);

impl platform::Driver for BoundData {
    type IdInfo = ();

    const OF_ID_TABLE: Option<of::IdTable<()>> = Some(&OF_TABLE);

    fn probe(pdev: &platform::Device<Core>, _: Option<&()>) -> Result<Pin<KBox<Self>>> {
        let dev = pdev.as_ref();
        let node = DeviceNode::of_device(dev).ok_or(ENOENT)?;
        let numbered = node
            .u32(c_str!("gpio-count"))
            .ok()
            .map(|count| count as usize);
        let first = node.u32(c_str!("first-gpio")).unwrap_or(0);
        let hardware = configure(&node, numbered, first)?;
        let state = Arc::pin_init(
            pin_init!(State {
                inner <- new_mutex!(Inner { hardware: Some(hardware), online: false }),
                count: numbered.unwrap_or(LEGACY.len()),
            }),
            GFP_KERNEL,
        )?;
        let mut data = KBox::new(
            Self {
                state: state.clone(),
                proc: None,
                attrs: None,
                character: None,
                wake: None,
            },
            GFP_KERNEL,
        )?;
        let ops = if numbered.is_none() {
            &LEGACY_OPS
        } else {
            &NUMBERED_OPS
        };
        data.character = Some(chrdev::Registration::new(
            c_str!("mi_t1_chip"),
            state.clone(),
            ops,
            None,
        )?);
        if numbered.is_none() {
            data.attrs = Some(DeviceGroup::new_shared(dev, state.clone())?);
        }
        let mut proc = Root::new();
        proc.add_file(c_str!("modem_t1_gpio_ctrl"), 0o777, state.clone())?;
        data.proc = Some(proc);
        data.wake = Wakeup::initialize(dev).ok().map(|(source, _)| source);
        state.inner.lock().online = true;
        Ok(KBox::into_pin(data))
    }
}

impl platform_pm::SleepOps for BoundData {
    fn suspend(dev: &Device) -> Result {
        lunar::dev_info!(dev, "mi_t1_suspend.\n");
        Ok(())
    }

    fn resume(dev: &Device) -> Result {
        lunar::dev_info!(dev, "mi_t1_resume.\n");
        Ok(())
    }
}

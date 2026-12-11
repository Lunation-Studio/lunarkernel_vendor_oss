// SPDX-License-Identifier: GPL-2.0

//! Platform driver sample on the `lunar` crate.
//!
//! The driver binds two devices and prints each step for the tests:
//!
//! - The fw_cfg node of the QEMU `virt` machine (`compatible = "qemu,fw-cfg-mmio"`; GKI does not
//!   build `CONFIG_FW_CFG_SYSFS`, so no other driver takes it). Probe maps its registers through
//!   `lunar::io`, selects the signature item and reads it (`fw_cfg signature: QEMU`), then adds
//!   the second device.
//! - A software platform device from `platform_soft.c` whose only resource is GIC SPI 100
//!   (unused on `virt`). Probe requests the IRQ with `lunar::irq::Registration` and has the C
//!   side make it pending once; the Rust handler is called by C through a function pointer, so
//!   this is the kCFI check. Remove prints the count (`irq count: 1`).
//!
//! On `rmmod` the release order is visible. The core unbinds fw_cfg first; dropping its driver
//! data drops [`ffi::SoftDevice`], which unregisters the IRQ device, so that device's whole unbind
//! runs in the middle:
//!
//! ```text
//! lunar_platform: remove fw_cfg (devres accessible: true)
//! <fw_cfg>: lunar_platform: drvdata dropped
//! lunar_platform: devres released                    (fw_cfg, field `marker`)
//! lunar_platform: remove irq device (irq count: 1)   (field `soft` drops)
//! <irq device>: lunar_platform: drvdata dropped
//! lunar_platform: devres released
//! lunar_platform: devm action released               (irq device)
//! lunar_platform: devm action released               (fw_cfg)
//! ```
//!
//! `devres released` comes from a [`Devres`] in the driver data, which the driver data drop
//! revokes; `devm action released` comes from [`devres::register`], which devres releases after
//! the driver has been unbound.

use core::convert::Infallible;

use core::sync::atomic::{
    AtomicU32,
    Ordering, //
};

use lunar::{
    device::{
        Bound,
        Core,
        Device, //
    },
    devres::{
        self,
        Devres, //
    },
    io::mem::IoMem,
    irq::{
        self,
        IrqReturn, //
    },
    of,
    platform,
    prelude::*,
    sync::aref::ARef, //
};

mod ffi;

lunar::module_platform_driver! {
    type: SampleDriver,
    name: "lunar_platform",
    authors: ["LunarKernel Developers"],
    description: "Rust platform driver sample on the lunar crate (QEMU fw_cfg, GIC SPI 100)",
    license: "GPL",
}

/// fw_cfg MMIO registers: data at 0, selector (16-bit big-endian) at 8, DMA at 16.
const FW_CFG_SIZE: usize = 0x18;

const FW_CFG_DATA: usize = 0x0;
const FW_CFG_SELECTOR: usize = 0x8;

/// Item 0 is the signature, "QEMU".
const FW_CFG_SIGNATURE: u16 = 0;

/// A device resource that only prints when it is released.
struct Marker(&'static str);

impl Drop for Marker {
    fn drop(&mut self) {
        pr_info!("{}\n", self.0);
    }
}

/// Counts the interrupts of the software device.
#[pin_data]
struct Counter {
    count: AtomicU32,
}

impl irq::Handler for Counter {
    fn handle(&self, _dev: &Device<Bound>) -> IrqReturn {
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        pr_info!("irq handled {}\n", n);
        IrqReturn::Handled
    }
}

lunar::of_device_table! {
    OF_TABLE {
        module_table: MODULE_OF_TABLE,
        info: <SampleDriver as platform::Driver>::IdInfo,
        entries: [
            (of::device_id(c"qemu,fw-cfg-mmio"), ()),
        ],
    },
}

#[pin_data(PinnedDrop)]
struct SampleDriver {
    pdev: ARef<platform::Device>,
    #[pin]
    marker: Devres<Marker>,
    /// fw_cfg device: its registers and the software device it added.
    regs: Option<Pin<KBox<Devres<IoMem<FW_CFG_SIZE>>>>>,
    soft: Option<ffi::SoftDevice>,
    /// Software device: its IRQ registration.
    irq: Option<Pin<KBox<irq::Registration<Counter>>>>,
}

impl SampleDriver {
    fn read_signature(
        pdev: &platform::Device<Core>,
    ) -> Result<Pin<KBox<Devres<IoMem<FW_CFG_SIZE>>>>> {
        let request = pdev.io_request_by_index(0).ok_or(ENODEV)?;
        let regs = lunar::io::iomap::<FW_CFG_SIZE>(request)?;
        let io = regs.access(pdev.as_ref())?;

        io.write16(FW_CFG_SIGNATURE.to_be(), FW_CFG_SELECTOR);
        let mut sig = [0u8; 4];
        for b in sig.iter_mut() {
            *b = io.read8(FW_CFG_DATA);
        }
        match core::str::from_utf8(&sig) {
            Ok(s) => pr_info!("fw_cfg signature: {}\n", s),
            Err(_) => pr_info!("fw_cfg signature: {:?}\n", sig),
        }
        Ok(regs)
    }

    fn request_irq(pdev: &platform::Device<Core>) -> Result<Pin<KBox<irq::Registration<Counter>>>> {
        let request = pdev.irq_by_index(0)?;
        let irq = request.irq();
        let reg = irq::register(
            request,
            irq::Flags::TRIGGER_NONE,
            c"lunar_platform",
            // Not a plain `Counter { .. }`: 6.12 and 6.18 disagree on the error type a plain
            // value initializes with.
            try_pin_init!(Counter {
                count: AtomicU32::new(0),
            }),
        )?;
        let ret = ffi::kick(irq);
        pr_info!("irq {} requested, kicked (ret {})\n", irq, ret);
        Ok(reg)
    }
}

impl platform::Driver for SampleDriver {
    type IdInfo = ();
    const OF_ID_TABLE: Option<of::IdTable<Self::IdInfo>> = Some(&OF_TABLE);

    fn probe(
        pdev: &platform::Device<Core>,
        info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>> {
        // The fw_cfg node matches the OF table; the software device only has a driver_override.
        let fw_cfg = info.is_some();
        pr_info!("probe ({})\n", if fw_cfg { "fw_cfg" } else { "irq device" });

        // Not `pdev.as_ref()` inside `try_pin_init!` below: on 6.18 the initializer binds the
        // already initialized field `pdev` under its name, which shadows the argument.
        let dev: &Device<Bound> = pdev.as_ref();

        // 6.12's `impl<T, E> Init<T, E> for T` is generic over the error type, so a plain value
        // needs it spelled out (6.18 infers `Infallible`).
        devres::register::<_, Infallible>(dev, Marker("devm action released"), GFP_KERNEL)?;

        let (regs, soft, irq) = if fw_cfg {
            let regs = Self::read_signature(pdev)?;
            let soft = ffi::SoftDevice::add().map_err(|err| {
                pr_err!("adding the irq device failed: {}\n", err.to_errno());
                err
            })?;
            (Some(regs), Some(soft), None)
        } else {
            (None, None, Some(Self::request_irq(pdev)?))
        };

        let this = KBox::pin_init(
            try_pin_init!(Self {
                pdev: pdev.into(),
                marker <- Devres::new::<Infallible>(dev, Marker("devres released")),
                regs,
                soft,
                irq,
            }),
            GFP_KERNEL,
        )?;

        dev_info!(dev, "lunar_platform: bound\n");

        Ok(this)
    }

    fn unbind(pdev: &platform::Device<Core>, this: Pin<&Self>) {
        if let Some(irq) = &this.irq {
            let n = irq.handler().count.load(Ordering::Relaxed);
            pr_info!("remove irq device (irq count: {})\n", n);
        } else {
            // The Devres is still accessible while the device is bound.
            let alive = this.marker.access(pdev.as_ref()).is_ok();
            pr_info!("remove fw_cfg (devres accessible: {})\n", alive);
        }
    }
}

#[pinned_drop]
impl PinnedDrop for SampleDriver {
    fn drop(self: Pin<&mut Self>) {
        dev_info!(self.pdev.as_ref(), "lunar_platform: drvdata dropped\n");
    }
}

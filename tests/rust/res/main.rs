// SPDX-License-Identifier: GPL-2.0

//! clk, regulator and firmware sample on the `lunar` crate.
//!
//! At load time the C half (`res_soft.c`) registers a 19.2 MHz fixed clock, a fixed 1.8 V
//! regulator and the software device `lunar_res_dev`; then the module registers the Rust platform
//! driver, which binds that device. Probe prints one line per resource for the tests:
//!
//! ```text
//! lunar_res: clk rate 19200000 Hz
//! lunar_res: vdd 1800000 uV (enabled)
//! lunar_res: firmware lunar_test.bin: 16 bytes, starts 4c 4e 52 33
//! lunar_res: bound
//! ```
//!
//! The clock stays prepared and enabled and the regulator enabled while the device is bound;
//! the driver data drop disables both (`lunar_res: resources released`). `rmmod` unregisters
//! the driver first, then the C half removes its devices.

use lunar::{
    clk::Clk,
    device::{
        Core,
        Device, //
    },
    driver,
    platform,
    prelude::*,
    regulator::{
        Enabled,
        Regulator, //
    }, //
};

mod ffi;

lunar::module! {
    type: Res,
    name: "lunar_res",
    description: "clk, regulator and firmware sample on the lunar crate",
}

/// The clock and the regulator, owned by the driver data.
struct ResDriver {
    clk: Clk,
    vdd: Option<Regulator<Enabled>>,
}

impl ResDriver {
    fn firmware(dev: &Device) -> Result {
        let fw = lunar::firmware::Firmware::request(c"lunar_test.bin", dev)?;
        let data = fw.data();
        let head = data.get(..4).ok_or(EINVAL)?;
        pr_info!(
            "firmware lunar_test.bin: {} bytes, starts {:02x} {:02x} {:02x} {:02x}\n",
            fw.size(),
            head[0],
            head[1],
            head[2],
            head[3]
        );
        Ok(())
    }
}

impl platform::Driver for ResDriver {
    type IdInfo = ();

    fn probe(
        pdev: &platform::Device<Core>,
        _info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>> {
        let dev: &Device = pdev.as_ref();

        let clk = Clk::get(dev, None)?;
        clk.prepare_enable()?;
        pr_info!("clk rate {} Hz\n", clk.rate().as_hz());

        let vdd = match Regulator::<lunar::regulator::Disabled>::get(dev, c"vdd")
            .and_then(|r| r.try_into_enabled().map_err(|e| e.error))
        {
            Ok(vdd) => vdd,
            Err(e) => {
                clk.disable_unprepare();
                return Err(e);
            }
        };
        let uv = vdd.get_voltage().map(|v| v.as_microvolts()).unwrap_or(-1);
        pr_info!("vdd {} uV (enabled)\n", uv);

        // From here on the driver data owns the clock and the regulator.
        // If the allocation fails, the value is dropped and `Drop` releases both.
        let this = KBox::pin(
            Self {
                clk,
                vdd: Some(vdd),
            },
            GFP_KERNEL,
        )?;

        Self::firmware(dev)?;
        pr_info!("bound\n");
        Ok(this)
    }
}

impl Drop for ResDriver {
    fn drop(&mut self) {
        self.vdd.take();
        self.clk.disable_unprepare();
        pr_info!("resources released\n");
    }
}

struct Res {
    // Fields drop in order: the driver goes before the devices it binds.
    _driver: Pin<KBox<driver::Registration<platform::Adapter<ResDriver>>>>,
    _soft: ffi::Soft,
}

impl lunar::Module for Res {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let soft = ffi::Soft::add()?;
        let driver = driver::Registration::register(c"lunar_res", module)?;
        Ok(Res {
            _driver: driver,
            _soft: soft,
        })
    }
}

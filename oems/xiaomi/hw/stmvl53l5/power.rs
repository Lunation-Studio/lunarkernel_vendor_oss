// SPDX-License-Identifier: GPL-2.0-only

//! External supplies and the sensor's register-controlled power states.

use crate::{
    protocol,
    Sensor, //
};
use lunar::{
    device::Device,
    pr_raw,
    prelude::*,
    regulator::Consumer,
    time::{
        delay_micros,
        tick_millis, //
    }, //
};

pub(crate) const ULP: u32 = 1;
pub(crate) const LP: u32 = 3;
pub(crate) const HP: u32 = 4;

pub(crate) struct Rails {
    _low: Rail,
    _high: Rail,
}

struct Rail {
    regulator: Consumer,
    off_max: i32,
}

impl Drop for Rail {
    fn drop(&mut self) {
        let _ = self.regulator.disable();
        let _ = self.regulator.set_load(0);
        let _ = self.regulator.set_voltage_range(0, self.off_max);
    }
}

impl Rails {
    pub(crate) fn enable(dev: &Device) -> Result<Self> {
        let high = Rail::enable(dev, true);
        let low = Rail::enable(dev, false);
        match (high, low) {
            (Ok(high), Ok(low)) => Ok(Self {
                _low: low,
                _high: high,
            }),
            (Err(err), _) | (_, Err(err)) => Err(err),
        }
    }
}

impl Rail {
    fn enable(dev: &Device, high: bool) -> Result<Self> {
        let (supply, name, label, on_uv, off_max, lines) = if high {
            (
                c_str!("_3P0_power"),
                "enable_regulator_3VX",
                "3P0",
                3_300_000,
                3_304_000,
                [186, 195, 200, 205],
            )
        } else {
            (
                c_str!("_1P8_power"),
                "enable_regulator_1V8",
                "1P8",
                1_800_000,
                1_800_000,
                [143, 152, 157, 162],
            )
        };
        let log_error = |stage: usize, error| {
            pr_raw!(err, "stmvl53l5 : Error at {}({})\n", name, lines[stage]);
            error
        };
        let mut regulator = Consumer::get(dev, supply).map_err(|err| log_error(0, err))?;
        pr_raw!(info, "stmvl53l5 : {} successful found\n", label);
        regulator
            .set_voltage(on_uv)
            .map_err(|err| log_error(1, err))?;
        if let Err(error) = regulator.set_load(85_000) {
            let error = log_error(2, error);
            let _ = regulator.set_voltage_range(0, on_uv);
            return Err(error);
        }
        if let Err(error) = regulator.enable() {
            let error = log_error(3, error);
            let _ = regulator.set_load(0);
            let _ = regulator.set_voltage_range(0, on_uv);
            return Err(error);
        }
        Ok(Self { regulator, off_max })
    }
}

impl Sensor {
    pub(crate) fn enable_power(&mut self) -> Result {
        self.rails = Some(Rails::enable(self.wire.bus.device())?);
        Ok(())
    }

    pub(crate) fn disable_power(&mut self) {
        drop(self.rails.take());
    }

    fn modify(&mut self, index: u16, and_mask: u8, or_mask: u8) -> i32 {
        let mut value = [0];
        let ret = self.wire.read_bytes(index, &mut value);
        if ret != 0 {
            return ret;
        }
        self.wire.byte(index, (value[0] & and_mask) | or_mask)
    }

    fn xshut(&mut self, high: bool) -> i32 {
        self.modify(9, 0xf8, if high { 4 } else { 2 })
    }

    fn sensor_regulators(&mut self, low: bool, high: bool) -> i32 {
        self.modify(15, 0xfc, (u8::from(!low) << 1) | u8::from(!high))
    }

    pub(crate) fn wait_mcu_boot(&mut self, state: u32, timeout: u32, delay: u32) -> i32 {
        let start = tick_millis();
        let timeout = if timeout == 0 { 500 } else { timeout };
        let delay = timeout.min(delay);
        self.ui_status = [0; 2];
        loop {
            let ret = self.wire.read_bytes(6, &mut self.ui_status[..1]);
            if ret != 0 {
                return ret;
            }
            let status = self.ui_status[0];
            if status & 0x80 != 0 {
                let ret = self.wire.read_bytes(7, &mut self.ui_status[1..]);
                if ret != 0 {
                    return ret;
                }
                return if self.ui_status[1] != 0 { -59 } else { -61 };
            }
            if (state == 0 && status & 1 == 0) || (state == 1 && status & 1 != 0) {
                if status & 8 == 0 {
                    return 0;
                }
                self.wire.read_bytes(7, &mut self.ui_status[1..]);
                return if self.ui_status[1] & 0x80 != 0 {
                    -50
                } else {
                    -69
                };
            }
            if state == 2 && status & 8 != 0 {
                return -69;
            }
            if protocol::expired(start, tick_millis(), timeout) {
                return -51;
            }
            if delay != 0 {
                delay_micros(delay.wrapping_mul(1000));
            }
        }
    }

    fn go_to_hp_idle(&mut self) -> Result<i32, i32> {
        match self.power_state {
            ULP => {
                crate::signed(self.xshut(true))?;
                crate::signed(self.sensor_regulators(true, true))?;
            }
            LP => {
                crate::signed(self.xshut(true))?;
            }
            0 if self.booted => {
                crate::signed(self.xshut(true))?;
            }
            _ => return Err(-42),
        }
        let ret = crate::signed(self.wait_mcu_boot(1, 0, 0))?;
        self.power_state = HP;
        Ok(ret)
    }

    fn set_hp_idle(&mut self) -> i32 {
        let previous = self.power_state;
        if previous == HP {
            return 0;
        }
        let transition = (|| {
            crate::signed(self.wire.page(0))?;
            let ret = self.go_to_hp_idle()?;
            if ret != 0 {
                return Err(ret);
            }
            Ok(self.wire.page(2))
        })();
        let ret = match transition {
            Ok(ret) => ret,
            Err(ret) => {
                self.wire.page(2);
                return ret;
            }
        };
        if ret != 0 || previous != ULP {
            return ret;
        }
        let ret = self.load_fw();
        self.firmware_loaded = ret >= 0;
        ret
    }

    pub(crate) fn set_power_mode(&mut self, target: u32) -> i32 {
        if self.power_state == 5 || (self.power_state == 0 && self.ui_status[1] & 0x40 == 0) {
            return -42;
        }
        if !matches!(target, ULP | LP | HP) {
            return -42;
        }
        if self.power_state == target {
            return 0;
        }
        if target == HP {
            return self.set_hp_idle();
        }
        if target == LP && self.power_state == ULP {
            let ret = self.set_hp_idle();
            if ret < 0 {
                return ret;
            }
        }
        let ret = self.wire.page(0);
        if ret < 0 {
            return ret;
        }
        let transition = (|| {
            if self.power_state != HP {
                self.go_to_hp_idle()?;
            }
            crate::signed(self.xshut(false))?;
            crate::signed(self.wait_mcu_boot(0, 0, 0))?;
            self.power_state = LP;
            if target == ULP {
                crate::signed(self.sensor_regulators(false, false))?;
                self.power_state = ULP;
            }
            Ok(self.wire.page(2))
        })();
        match transition {
            Ok(ret) => ret,
            Err(ret) => {
                self.wire.page(2);
                ret
            }
        }
    }
}

pub(crate) fn power_name(state: u32) -> &'static str {
    match state {
        0 => "power off",
        ULP => "Ultra Low power idle",
        LP => "Low power idle",
        HP => "High power idle",
        5 => "Ranging",
        _ => "(null)",
    }
}

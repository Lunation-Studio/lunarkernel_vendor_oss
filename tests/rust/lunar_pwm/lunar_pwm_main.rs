// SPDX-License-Identifier: GPL-2.0

//! PWM chip sample on the `lunar` crate.
//!
//! At load time the module registers a Rust platform driver and the C half adds the device
//! `lunar_pwm_dev` for it. Probe registers a 2-channel `lunar::pwm` chip whose `apply` prints
//! and records the state it gets and whose `get_state` returns the recorded state; `request`,
//! `free` and `get_state` print too. The tests drive it through `/sys/class/pwm/pwmchipN`.
//!
//! On `rmmod` the device is unbound first (`unbind`, `drvdata dropped`); devres then removes
//! the chip, and the chip data is dropped when the last chip reference goes
//! (`chip data dropped`), after the removal.

use kernel::{
    c_str,
    error::from_err_ptr,
    new_mutex,
    sync::Mutex, //
};
use lunar::ffi::c_void;
use lunar::{
    device::{
        self,
        Bound,
        Core, //
    },
    driver,
    platform,
    prelude::*,
    pwm::{
        self,
        Chip,
        Polarity,
        PwmOps,
        State, //
    },
    sync::aref::ARef, //
};

lunar::module! {
    type: LunarPwm,
    name: "lunar_pwm",
    authors: ["LunarKernel Developers"],
    description: "PWM chip sample on the lunar crate",
    license: "GPL",
}

extern "C" {
    fn lunar_pwm_soft_add() -> *mut c_void;
    fn lunar_pwm_soft_del(pdev: *mut c_void);
}

/// The device added by the C half.
struct Soft(*mut c_void);

// SAFETY: the pointer is only handed back to `lunar_pwm_soft_del`, from any thread.
unsafe impl Send for Soft {}

// SAFETY: `Soft` has no methods that use the pointer through `&self`.
unsafe impl Sync for Soft {}

impl Soft {
    fn add() -> Result<Self> {
        // SAFETY: an FFI call with no further requirements.
        let soft = from_err_ptr(unsafe { lunar_pwm_soft_add() })?;
        Ok(Soft(soft))
    }
}

impl Drop for Soft {
    fn drop(&mut self) {
        // SAFETY: `self.0` came from `lunar_pwm_soft_add` and is deleted only here.
        unsafe { lunar_pwm_soft_del(self.0) };
    }
}

const OFF: State = State {
    period_ns: 0,
    duty_cycle_ns: 0,
    polarity: Polarity::Normal,
    enabled: false,
    usage_power: false,
};

/// The chip data: the last state applied to each channel.
#[pin_data(PinnedDrop)]
struct PwmData {
    #[pin]
    states: Mutex<[State; 2]>,
}

// The generic release adapter calls the C callback saved by pwmchip_alloc().
// Its branch must be covered and checked against the real vmlinux callee.
#[used]
#[link_section = ".rodata..lunar_external_indirect"]
static RELEASE_KCFI: pwm::ReleaseKcfiRecord = Chip::<PwmData>::release_kcfi_record();

#[pinned_drop]
impl PinnedDrop for PwmData {
    fn drop(self: Pin<&mut Self>) {
        pr_info!("chip data dropped\n");
    }
}

impl PwmOps for PwmData {
    fn request(_chip: &Chip<Self>, pwm: &pwm::Device, _parent: &device::Device<Bound>) -> Result {
        pr_info!("request pwm{}\n", pwm.hwpwm());
        Ok(())
    }

    fn free(_chip: &Chip<Self>, pwm: &pwm::Device, _parent: &device::Device<Bound>) {
        pr_info!("free pwm{}\n", pwm.hwpwm());
    }

    fn apply(
        chip: &Chip<Self>,
        pwm: &pwm::Device,
        state: &State,
        _parent: &device::Device<Bound>,
    ) -> Result {
        pr_info!(
            "apply pwm{}: period {} duty {} polarity {:?} enabled {}\n",
            pwm.hwpwm(),
            state.period_ns,
            state.duty_cycle_ns,
            state.polarity,
            state.enabled
        );
        let i = pwm.hwpwm() as usize;
        chip.drvdata().states.lock()[i] = *state;
        Ok(())
    }

    const HAS_GET_STATE: bool = true;

    fn get_state(
        chip: &Chip<Self>,
        pwm: &pwm::Device,
        _parent: &device::Device<Bound>,
    ) -> Result<State> {
        pr_info!("get_state pwm{}\n", pwm.hwpwm());
        Ok(chip.drvdata().states.lock()[pwm.hwpwm() as usize])
    }
}

struct PwmDriver {
    _chip: ARef<Chip<PwmData>>,
}

impl platform::Driver for PwmDriver {
    type IdInfo = ();

    fn probe(
        pdev: &platform::Device<Core>,
        _info: Option<&Self::IdInfo>,
    ) -> Result<Pin<KBox<Self>>> {
        let dev: &device::Device<Bound> = pdev.as_ref();
        let chip = Chip::new(
            dev,
            2,
            try_pin_init!(PwmData {
                states <- new_mutex!([OFF; 2]),
            }),
        )?
        .register()?;
        pr_info!("chip registered ({} channels)\n", chip.num_channels());
        Ok(KBox::pin(PwmDriver { _chip: chip }, GFP_KERNEL)?)
    }

    fn unbind(_pdev: &platform::Device<Core>, _this: Pin<&Self>) {
        pr_info!("unbind\n");
    }
}

impl Drop for PwmDriver {
    fn drop(&mut self) {
        pr_info!("drvdata dropped\n");
    }
}

struct LunarPwm {
    // Fields drop in order: the device goes (which unbinds it), then the driver.
    _soft: Soft,
    _driver: Pin<KBox<driver::Registration<platform::Adapter<PwmDriver>>>>,
}

impl kernel::Module for LunarPwm {
    fn init(module: &'static ThisModule) -> Result<Self> {
        let driver = KBox::pin_init(
            driver::Registration::new(c_str!("lunar_pwm"), module),
            GFP_KERNEL,
        )?;
        let soft = Soft::add()?;
        Ok(LunarPwm {
            _soft: soft,
            _driver: driver,
        })
    }
}

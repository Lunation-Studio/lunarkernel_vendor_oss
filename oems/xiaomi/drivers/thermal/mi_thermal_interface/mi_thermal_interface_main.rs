// SPDX-License-Identifier: GPL-2.0
//! Stock thermal mailboxes with native subsystem ownership; private thermal layout is in ffi/.
//! The stock_os3 option selects the HyperOS 3 stock attribute set, panel client and charger
//! backend.
#![deny(unsafe_code)]
mod ffi;

use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicU32,
    AtomicU8,
    Ordering, //
};
use kernel::{
    c_str,
    str::CStr,
    sync::Arc, //
};
use lunar::ffi::c_int;
#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
use lunar::ffi::c_long;
use lunar::{
    cpufreq::{
        Limit,
        PolicyRef,
        Request, //
    },
    of::{
        Node,
        OwnedString, //
    },
    parse::Input,
    power_supply::Supply,
    prelude::*,
    sync::StaticMutex,
    sysfs::{
        AttrGroup,
        DeviceGroup,
        SysfsBuf, //
    },
    workqueue::{
        DelayedWork,
        DelayedWorkFn,
        Queue,
        WorkContext, //
    }, //
};

lunar::module! {
    type: ThermalInterface,
    name: "mi_thermal_interface",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi thermal and power-save sysfs interface, in Rust",
    license: "GPL",
}

struct Cpu {
    id: u32,
    index: usize,
    table: KVec<u32>,
    request: Request,
}

fn make_cpu(id: u32) -> Result<Cpu> {
    let policy = PolicyRef::get(id).ok_or_else(|| {
        pr_err!("cpu_thermal_init: cpufreq policy not found for cpu{}\n", id);
        ENODEV
    })?;
    pr_err!("cpu_thermal_init cpu={}\n", id);
    let cpu_id = policy.cpu();
    let count = policy.frequency_count();
    if count == 0 {
        return Err(ENODEV);
    }
    let mut table = KVec::with_capacity(count as usize, GFP_KERNEL)?;
    let mut ceiling = u32::MAX;
    for _ in 0..count {
        let mut next = 0;
        for n in 0..count {
            let frequency = policy.frequency(n);
            if frequency < ceiling && frequency > next {
                next = frequency;
            }
        }
        if next == 0 {
            pr_warn!("cpu_thermal_init: table has duplicate entries\n");
        }
        table.push(next, GFP_KERNEL)?;
        ceiling = next;
    }
    let request = policy
        .into_request(Limit::Maximum, table[0] as i32)
        .inspect_err(|error| {
            pr_err!(
                "cpu_thermal_init: Failed to add freq constraint ({})\n",
                error.to_errno()
            );
        })?;
    Ok(Cpu {
        id: cpu_id,
        index: 0,
        table,
        request,
    })
}

struct State {
    integers: [i32; 39],
    strings: [[u8; 128]; 7],
    lengths: [usize; 7],
    sensor: Option<OwnedString>,
    cpus: [Option<Cpu>; 32],
    panel: Option<ffi::Panel>,
    registration: Option<ffi::PanelRegistration>,
    panel_attempted: bool,
    retries: i32,
    pending: [Option<u32>; 32],
}

const fn initial_integers() -> [i32; 39] {
    let mut values = [0; 39];
    values[3] = -1;
    values[15] = -1;
    values[28] = 10;
    values[29] = 10;
    values[34] = -1;
    values[37] = -1;
    values[38] = -1;
    values
}

static STATE: StaticMutex<State> = StaticMutex::new(State {
    integers: initial_integers(),
    strings: [[0; 128]; 7],
    lengths: [0; 7],
    sensor: None,
    cpus: [const { None }; 32],
    panel: None,
    registration: None,
    panel_attempted: false,
    retries: 10,
    pending: [None; 32],
});

/// What the screen lock serializes besides the notifications themselves. The display provider
/// is kept here, not in `STATE`: `ScreenWork` holds `STATE` while it subscribes, so a callback
/// that came in during the subscription would deadlock on `STATE`.
struct Screen {
    /// The display provider of core/state; `None` when its registration failed.
    #[cfg(CONFIG_LUNAR_CORE_STATE)]
    display: Option<lunar::core::state::Provider>,
}

static SCREEN_LOCK: StaticMutex<Screen> = StaticMutex::new(Screen {
    #[cfg(CONFIG_LUNAR_CORE_STATE)]
    display: None,
});

static SCREEN_LIGHT: AtomicU8 = AtomicU8::new(0);
static SCREEN_STATE: AtomicU8 = AtomicU8::new(0);
static SCREEN_LAST: AtomicI32 = AtomicI32::new(0);
static USB_ONLINE: AtomicI32 = AtomicI32::new(0);

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
static SCENE_WARNED: AtomicBool = AtomicBool::new(false);

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
static EVENT_WARNED: AtomicBool = AtomicBool::new(false);

static PANEL_WARNED: AtomicBool = AtomicBool::new(false);

fn locked<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().expect("thermal state initialized"))
}

fn string_slot(id: u32) -> Option<usize> {
    match id {
        5 => Some(0),
        7 => Some(1),
        8 => Some(2),
        9 => Some(3),
        31 => Some(4),
        33 => Some(5),
        36 => Some(6),
        _ => None,
    }
}

fn show_value(_: &(), id: u32, output: &mut SysfsBuf<'_>) -> Result<usize> {
    match id {
        1 | 2 => Ok(0),
        4 => output.write_fmt(format_args!(
            "{}\n",
            SCREEN_STATE.load(Ordering::Acquire) as i32
        )),
        35 => output.write_fmt(format_args!("{}\n", USB_ONLINE.load(Ordering::Acquire))),
        30 => Ok(output.write_bytes(b"ABT-SENSOR")),
        6 => Ok(locked(|state| {
            output.write_bytes(state.sensor.as_ref().map_or(b"invalid", |s| s.as_bytes()))
        })),
        _ => locked(|state| {
            if let Some(slot) = string_slot(id) {
                Ok(output.write_bytes(&state.strings[slot][..state.lengths[slot]]))
            } else if let Some(&value) = state.integers.get(id as usize) {
                output.write_fmt(format_args!("{}\n", value))
            } else {
                Err(EINVAL)
            }
        }),
    }
}

fn cpu_limit(state: &mut State, id: u32, frequency: u32) {
    // Keep duplicate policy-id requests: changing their number changes the
    // aggregate cap. Stock updates only the first entry of the reversed list.
    let Some(cpu) = state
        .cpus
        .iter_mut()
        .rev()
        .flatten()
        .find(|cpu| cpu.id == id)
    else {
        // Built in, thermald may write before the cpufreq driver (a vendor
        // module) is up. Keep the command and replay it in ti_late_init().
        // The module form keeps the stock behaviour (dropped).
        if !cfg!(MODULE) && (id as usize) < state.pending.len() {
            state.pending[id as usize] = Some(frequency);
        }
        return;
    };
    let Some(index) = cpu.table.iter().position(|&freq| freq <= frequency) else {
        return;
    };
    if index != cpu.index {
        // Keep the stock cache-before-update order, including QoS failure
        // suppression of an identical later command. The mutex fixes races.
        cpu.index = index;
        let _ = cpu.request.update(cpu.table[index] as i32);
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
fn xpu_limit(input: &Input) -> Result {
    let bytes = input.bytes();
    if !bytes.windows(5).any(|s| s == b"gpuss") && !bytes.windows(6).any(|s| s == b"nsphmx") {
        return Ok(());
    }
    if bytes
        .split(|b| matches!(*b, b' ' | b'\t'..=b'\r'))
        .filter(|s| !s.is_empty())
        .take(2)
        .any(|s| s.len() >= 64)
    {
        return Err(EINVAL);
    }
    let (mut zone, mut device, mut level) = ([0; 64], [0; 64], 0);
    if lunar::parse::sscanf_xpu(input.cstr(), &mut zone, &mut device, &mut level) != 3 {
        pr_err!("xpu_upper_level_limit_store, input param error, can not prase xpu param\n");
        return Err(EINVAL);
    }
    let zone_end = zone.iter().position(|&c| c == 0).ok_or(EINVAL)?;
    let device_end = device.iter().position(|&c| c == 0).ok_or(EINVAL)?;
    let zone = CStr::from_bytes_with_nul(&zone[..=zone_end]).map_err(|_| EINVAL)?;
    let device = CStr::from_bytes_with_nul(&device[..=device_end]).map_err(|_| EINVAL)?;
    if ffi::xpu_limit(zone, device, level).is_err() {
        pr_err!("Unable to get thermal zone to set level\n");
    }
    Ok(())
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
fn mca_scene(value: c_long) {
    if !ffi::mca_scene(value as i32) && !SCENE_WARNED.swap(true, Ordering::Relaxed) {
        pr_err!("mca_smartchg_set_scene provider unavailable\n");
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
fn mca_event(value: i32) {
    if !ffi::mca_event(value) && !EVENT_WARNED.swap(true, Ordering::Relaxed) {
        pr_err!("mca_event_block_notify provider unavailable\n");
    }
}

fn store_value(_: &(), id: u32, bytes: &[u8]) -> Result<usize> {
    let input = Input::new(bytes)?;
    if id == 1 {
        let (mut cpu, mut frequency) = (0, 0);
        if lunar::parse::sscanf_cpu_frequency(input.cstr(), &mut cpu, &mut frequency) != 2 {
            pr_err!("input param error, can not prase param\n");
            return Err(EINVAL);
        }
        locked(|state| cpu_limit(state, cpu, frequency));
    } else if id == 2 {
        #[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
        xpu_limit(&input)?;
    } else {
        #[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
        store_charger(id, &input);
        #[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
        locked(|state| {
            if let Some(slot) = string_slot(id) {
                let data = input.bytes();
                let n = data.len().min(127);
                state.strings[slot].fill(0);
                state.strings[slot][..n].copy_from_slice(&data[..n]);
                state.lengths[slot] = n;
                if id == 7 || id == 36 {
                    mca_event(lunar::parse::simple_long(input.cstr()) as i32);
                }
            } else if let Some(value) = state.integers.get_mut(id as usize) {
                let parsed = lunar::parse::simple_long(input.cstr());
                *value = parsed as i32;
                if id == 3 {
                    mca_scene(parsed);
                }
            }
        });
    }
    Ok(bytes.len())
}

/// The HyperOS 3 mailbox store. Saves like the popsicle one, then sends the scene (id 3) and the
/// board temperature (id 7) to the charger chain, which handles event 1 itself (firmware write
/// and the MCA_SMARTCHG_SCENE uevent). The chain sleeps in its firmware writes, so it runs after
/// the mailbox lock is dropped; stock calls it without a lock.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
fn store_charger(id: u32, input: &Input) {
    let event = locked(|state| {
        if let Some(slot) = string_slot(id) {
            let data = input.bytes();
            let n = data.len().min(127);
            state.strings[slot].fill(0);
            state.strings[slot][..n].copy_from_slice(&data[..n]);
            state.lengths[slot] = n;
            // Stock sends the original input as an int, divided by 100 toward zero.
            (id == 7).then(|| {
                let temp = lunar::parse::simple_long(input.cstr()) as i32;
                (ffi::CHARGER_BOARD_TEMP, temp / 100)
            })
        } else if let Some(value) = state.integers.get_mut(id as usize) {
            let parsed = lunar::parse::simple_long(input.cstr());
            *value = parsed as i32;
            // Stock sends the saved scene, the low 32 bits of the parsed value.
            (id == 3).then_some((ffi::CHARGER_THERMAL_SCENE, parsed as i32))
        } else {
            None
        }
    });
    let Some((event, value)) = event else {
        return;
    };
    let result = ffi::charger_event(event, value);
    // Stock ignores the scene result.
    if event == ffi::CHARGER_BOARD_TEMP && result != 0 {
        pr_err!(
            "thermal_board_sensor_temp_store: charger_notifier_call_chain error:{}\n",
            result
        );
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
lunar::kobj_attrs! {
    group ThermalAttrs for () via (show_value, store_value) {
        temp_state: rw(0),
        cpu_limits: rw(1),
        xpu_upper_level_limit: rw(2),
        sconfig: rw(3),
        screen_state: ro(4),
        boost: rw(5, 0o644),
        board_sensor: ro(6),
        board_sensor_temp: rw(7),
        board_sensor_second_temp: rw(8),
        board_sensor_other_temp: rw(9),
        balance_mode: rw(10),
        modem_limit: rw(11),
        wifi_limit: rw(12),
        flash_state: rw(13),
        torch_level: rw(14),
        torch_real_level: rw(15),
        thermal_max_brightness: rw(16),
        display_therm_temp: rw(17),
        voice_limit: rw(18),
        super_hdr: rw(19),
        cloud_game: rw(20),
        dynamic_tj: rw(21),
        market_download_limit: rw(22),
        board_sensor_temp_comp: rw(23),
        poor_modem_limit: rw(24),
        cpu_nolimit_temp: rw(25),
        ntn_limit: rw(26),
        modem_level: rw(27),
        special_cpu_limit: rw(28),
        temp_aware: rw(29),
        ambient_sensor: ro(30),
        ambient_sensor_temp: rw(31),
        boot_complete: rw(32),
        board_sensor_charge_temp: rw(33),
        charger_temp: rw(34),
        usb_online: ro(35),
        mi_thermal_qos_level: rw(36),
    }
}

// The 29 HyperOS 3 attributes in stock order: the popsicle set without xpu_upper_level_limit,
// super_hdr, cloud_game, dynamic_tj, special_cpu_limit, temp_aware, board_sensor_charge_temp
// and mi_thermal_qos_level; same ids, so show and store are shared.
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
lunar::kobj_attrs! {
    group ThermalAttrs for () via (show_value, store_value) {
        temp_state: rw(0),
        cpu_limits: rw(1),
        sconfig: rw(3),
        screen_state: ro(4),
        boost: rw(5, 0o644),
        board_sensor: ro(6),
        board_sensor_temp: rw(7),
        board_sensor_second_temp: rw(8),
        board_sensor_other_temp: rw(9),
        balance_mode: rw(10),
        modem_limit: rw(11),
        wifi_limit: rw(12),
        flash_state: rw(13),
        torch_level: rw(14),
        torch_real_level: rw(15),
        thermal_max_brightness: rw(16),
        display_therm_temp: rw(17),
        voice_limit: rw(18),
        market_download_limit: rw(22),
        board_sensor_temp_comp: rw(23),
        poor_modem_limit: rw(24),
        cpu_nolimit_temp: rw(25),
        ntn_limit: rw(26),
        modem_level: rw(27),
        ambient_sensor: ro(30),
        ambient_sensor_temp: rw(31),
        boot_complete: rw(32),
        charger_temp: rw(34),
        usb_online: ro(35),
    }
}

lunar::kobj_attrs! {
    group PowerAttrs for () via (show_value, store_value) {
        powersave_mode: rw(37),
        power_level: rw(38),
    }
}

struct FilesEntry<G: AttrGroup<Data = ()>> {
    group: DeviceGroup<G>,
    _device: ffi::ThermalDevice,
}

struct Files {
    thermal: Option<FilesEntry<ThermalAttrs>>,
    power: Option<FilesEntry<PowerAttrs>>,
}

static FILES: StaticMutex<Files> = StaticMutex::new(Files {
    thermal: None,
    power: None,
});

static DATA: () = ();

fn create_files<G: AttrGroup<Data = ()>>(name: &CStr, create_name: &str) -> Result<FilesEntry<G>> {
    pr_err!("start to create_thermal_message_node level\n");
    let device = ffi::ThermalDevice::new(name).inspect_err(|_| {
        pr_err!("Unable to create_thermal_message_node\n");
    })?;
    let group = DeviceGroup::new(device.device(), &DATA).inspect_err(|error| {
        pr_err!(
            "{} ERROR: Cannot create sysfs structure!:{}\n",
            create_name,
            error.to_errno()
        );
    })?;
    Ok(FilesEntry {
        group,
        _device: device,
    })
}

fn files_init() {
    // Create/drain outside FILES: a store may synchronously notify and need FILES too.
    if FILES.lock().expect("files initialized").thermal.is_none() {
        if let Ok(entry) = create_files(c_str!("thermal_message"), "create_thermal_message_node") {
            FILES.lock().expect("files initialized").thermal = Some(entry);
        }
    }
    if FILES.lock().expect("files initialized").power.is_none() {
        if Node::by_name(c_str!("power_save")).is_none() {
            pr_err!(
                "mi_thermal_interface_init:Thermal: Can not parse mi_powersave node, return -22\n"
            );
        }
        if let Ok(entry) = create_files(c_str!("power_save"), "create_mi_powersave_node") {
            FILES.lock().expect("files initialized").power = Some(entry);
        }
    }
}

fn devices_ready() -> bool {
    let files = FILES.lock().expect("files initialized");
    files.thermal.is_some() && files.power.is_some()
}

/// Retries the two devices once a thermal zone gives the thermal class (HyperOS 3 form; stock
/// has no such path and stays without the files).
#[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
fn files_retry() -> bool {
    if !ffi::ThermalDevice::class_ready() {
        return false;
    }
    files_init();
    devices_ready()
}

fn notify(name: &CStr) {
    if let Some(entry) = &FILES.lock().expect("files initialized").thermal {
        entry.group.notify(name);
    }
}

fn screen_event(tag: c_int, valid: bool, event: c_int, early: bool) {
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
        notify(c_str!("screen_state"));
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
    use lunar::core::state::Display;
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
fn register_display() {
    use lunar::core::state::{
        Priority,
        Provider,
        Topic, //
    };
    let provider = Provider::register(Topic::Display, Priority::Oem, c_str!("mi_thermal"));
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

struct ScreenWork;

impl DelayedWorkFn for ScreenWork {
    fn run(&self, context: &WorkContext<'_>) {
        locked(|state| {
            let Some(node) = Node::by_name(c_str!("thermal-screen")) else {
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

// The mailbox contains only the last copied property result (negative errno or value).
static USB_SAMPLE_VALUE: AtomicI32 = AtomicI32::new(0);
static USB_SAMPLE_ERROR: AtomicI32 = AtomicI32::new(0);
static USB_SAMPLE_LOCK: StaticMutex<()> = StaticMutex::new(());

struct UsbWork;

impl DelayedWorkFn for UsbWork {
    fn run(&self, _: &WorkContext<'_>) {
        // Snapshot the pair together; release the mailbox before notifying sysfs readers.
        let (value, error) = {
            let _guard = USB_SAMPLE_LOCK.lock().expect("USB sample initialized");
            (
                USB_SAMPLE_VALUE.load(Ordering::Relaxed),
                USB_SAMPLE_ERROR.load(Ordering::Relaxed),
            )
        };
        if error == 0 {
            USB_ONLINE.store(value, Ordering::Release);
            notify(c_str!("usb_online"));
        } else {
            pr_err!("usb online read error:{}\n", error);
        }
    }
}

struct UsbObserver(Arc<DelayedWork<UsbWork>>);

impl lunar::notifier::SupplyObserver for UsbObserver {
    fn event(&self, supply: Option<&Supply<'_>>) -> i32 {
        if let Some(supply) = supply.filter(|supply| supply.named(c_str!("usb"))) {
            // The subsystem retains the provider only through this callback. Never queue a
            // supply/device/function pointer: unregister drains changed_work, not our worker.
            let sample = supply.online();
            {
                let _guard = USB_SAMPLE_LOCK.lock().expect("USB sample initialized");
                match sample {
                    Ok(value) => {
                        USB_SAMPLE_VALUE.store(value, Ordering::Relaxed);
                        USB_SAMPLE_ERROR.store(0, Ordering::Relaxed);
                    }
                    Err(error) => USB_SAMPLE_ERROR.store(error.to_errno(), Ordering::Relaxed),
                }
            }
            self.0.schedule(0);
        }
        1
    }
}

fn init_cpus(state: &mut State) -> bool {
    for id in lunar::cpu::possible_cpus().filter(|&id| id < 32) {
        if state.cpus[id as usize].is_none() {
            match make_cpu(id) {
                Ok(cpu) => state.cpus[id as usize] = Some(cpu),
                Err(_) => return false,
            }
        }
    }
    true
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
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

/// Late-init retry budget: 120 tries at 5 s, the same 10 minutes the
/// builtin screen work allows. Stock retries without limit.
const LATE_INIT_RETRIES: u32 = 120;

struct RetryWork {
    left: AtomicU32,
}

impl DelayedWorkFn for RetryWork {
    fn run(&self, context: &WorkContext<'_>) {
        #[cfg(not(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3))]
        if late_init() {
            return;
        }
        #[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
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

struct ThermalInterface {
    retry: Option<DelayedWork<RetryWork>>,
    notifier: Option<lunar::notifier::SupplyNotifier<UsbObserver>>,
    usb: Option<Arc<DelayedWork<UsbWork>>>,
    screen: Option<DelayedWork<ScreenWork>>,
}

impl kernel::Module for ThermalInterface {
    fn init(_: &'static ThisModule) -> Result<Self> {
        STATE.init(c_str!("thermal_state"))?;
        FILES.init(c_str!("thermal_files"))?;
        SCREEN_LOCK.init(c_str!("thermal_screen"))?;
        USB_SAMPLE_LOCK.init(c_str!("thermal_usb_sample"))?;
        // After the last step that can fail, so that a failed init leaves no provider behind;
        // before the screen work, which subscribes to the panel.
        #[cfg(CONFIG_LUNAR_CORE_STATE)]
        register_display();
        locked(|state| {
            if !cfg!(MODULE) {
                state.retries = 120;
            }
        });
        let screen = Queue::new(c_str!("screen_state_wq"), 0x6000a, 1)
            .and_then(|queue| DelayedWork::new(ScreenWork, Some(queue)))
            .ok();
        if let Some(work) = &screen {
            work.schedule(1250);
        }
        let cpus_ready = locked(init_cpus);
        let sensor = Node::by_name(c_str!("thermal-message"))
            .and_then(|node| node.string(c_str!("board-sensor")).ok());
        if let Some(value) = &sensor {
            pr_info!("of_parse_thermal_message board sensor: {}\n", &**value);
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
        #[cfg(CONFIG_LUNAR_XIAOMI_THERMAL_INTERFACE_STOCK_OS3)]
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
        let (thermal, power) = {
            let mut files = FILES.lock().expect("files initialized");
            (files.thermal.take(), files.power.take())
        };
        pr_err!("destroy_thermal_message_node:destroy_thermal_message_node");
        drop(thermal);
        pr_err!("destroy_mi_powersave_node:destroy_mi_powersave_node");
        drop(power);
        locked(|state| {
            for cpu in &mut state.cpus {
                *cpu = None;
            }
            state.sensor = None;
            state.panel = None;
        });
    }
}

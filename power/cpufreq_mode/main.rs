// SPDX-License-Identifier: GPL-2.0

//! A CPU frequency cap for the powersave power mode of the focused app.
//!
//! core/state's `power_mode` item says which mode the user chose for the app in front. While it
//! is `powersave`, `mode` is 2 and `powersave_cap_pct` is above 0, every CPUFreq policy gets a
//! maximum frequency request at the highest table frequency that does not exceed
//! `cpuinfo_max_freq * powersave_cap_pct / 100` (the lowest table frequency when none does).
//! Otherwise the request stays at the QoS default, which caps nothing. Mode 1 (shadow, the
//! default) changes no frequency and only records how long each policy stays at each frequency
//! while the mode is `powersave`, so a day with the feature in shadow mode shows what a cap
//! would have cut.
//!
//! - `/proc/sys/lunar/power/cpufreq_mode/mode`: 0 off, 1 shadow, 2 enforce.
//! - `/proc/sys/lunar/power/cpufreq_mode/powersave_cap_pct`: 0 to 100, 0 caps nothing; the boot
//!   value is `CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT`.
//! - `/sys/kernel/lunar/power/cpufreq_mode/stats`: `powersave_entries`, `powersave_ms`,
//!   `qos_updates`, `qos_errors` and `policies`.
//! - `/sys/kernel/lunar/power/cpufreq_mode/policy<N>/cap_khz`: the cap now applied, 0 for none.
//! - `/sys/kernel/lunar/power/cpufreq_mode/policy<N>/powersave_time_in_state`: `<kHz> <ms>` per
//!   table frequency, the time spent there while the mode was `powersave` and `mode` was not 0.
//!
//! Locking: `CTL` (a mutex) owns the policies and their requests; `TIS` (an IRQ-safe spinlock)
//! holds what the `cpu_frequency` probe and the sysfs reads touch; `HOOK` (a mutex) owns the
//! probe registration. `HOOK` is never taken under `CTL`, and nothing that registers or
//! unregisters the probe (which takes the CPU hotplug lock) runs under `CTL`: CPUFreq removes a
//! policy with the hotplug lock held and waits for `CTL` in our callback. No policy semaphore is
//! taken under `CTL` either: CPUFreq holds one while it calls the policy notifier chain, in
//! which that callback waits for `CTL`; so a policy's details are read before `CTL` is taken.
//! The sysfs reads take only `TIS`, so removing a policy's files (under `CTL` when an attach
//! fails) cannot wait for a reader that waits for `CTL`.

#![deny(unsafe_code)]

use core::sync::atomic::{
    AtomicBool,
    AtomicU32,
    AtomicU64,
    Ordering, //
};

use lunar_core::state::{
    self,
    PowerMode,
    Topic, //
};

use lunar_core::stats;

use lunar::cpufreq::{
    Limit,
    Policy,
    PolicyNotifier,
    PolicyObserver,
    PolicyRef,
    Request, //
};

use lunar::cpumask::{
    CpuId,
    CpumaskVar, //
};

use lunar::prelude::*;

use lunar::str::CString;

use lunar::sync::{
    StaticMutex,
    StaticSpin, //
};

use lunar::sysctl::{
    UintHandler,
    UintRequest, //
};

use lunar::sysfs::{
    Group,
    KObj,
    Parent,
    SysfsBuf, //
};

use lunar::time::{
    Instant,
    Monotonic, //
};

use lunar::vendor_hook::Registration;

use lunar::workqueue::{
    DelayedWork,
    DelayedWorkFn,
    WorkContext, //
};

mod ffi;

lunar::module! {
    type: CpufreqMode,
    name: "lunar_cpufreq_mode",
    description: "CPU frequency cap for the powersave power mode",
}

/// One slot per possible policy, indexed by the policy's first related CPU (the `N` of
/// `policy<N>`), which stays the same for the policy's lifetime.
const SLOTS: usize = ffi::NR_CPUS;

/// `FREQ_QOS_MAX_DEFAULT_VALUE` (`S32_MAX`): a maximum request that caps nothing.
const QOS_MAX_DEFAULT: i32 = i32::MAX;

/// No slot, in a CPU-to-slot map.
const NONE: u16 = u16::MAX;

const _: () = assert!(SLOTS < NONE as usize);
const _: () = assert!(ffi::DEFAULT_CAP_PCT <= 100);

/// An attached policy.
struct Slot {
    /// The `policy<N>` files, removed (waiting for readers) before the directory goes.
    _files: Group<PolicyFiles>,
    _kobj: KObj,
    /// The maximum request; it holds the policy reference.
    request: Request,
    /// The valid frequencies of the table at attach time, in table order.
    freqs: KVec<u32>,
    cpuinfo_max: u32,
    /// The cap that the request applies now, 0 for none.
    cap: u32,
}

struct Ctl {
    slots: [Option<Slot>; SLOTS],
    /// The slot of each CPU of an attached policy.
    cpu_slot: [u16; SLOTS],
    /// `/sys/kernel/lunar/power/cpufreq_mode`, set at init.
    dir: Option<KObj>,
    /// Counts `CPUFREQ_REMOVE_POLICY` calls, attached policy or not.
    removals: u32,
    /// The probe generation that the frequencies were last seeded for.
    seeded: u32,
}

/// What the probe and the sysfs reads of one policy use.
struct TisSlot {
    /// `(kHz, ns)` per table frequency; `None` while the slot is empty.
    freqs: Option<KVec<(u32, u64)>>,
    /// The policy's current frequency, 0 while unknown.
    cur: u32,
    /// The probe generation of the last event, so that a sampled frequency never overwrites an
    /// event seen since the probe was registered.
    seen: u32,
    /// Start of the open segment at `cur`, while the window is open.
    since: Option<Instant<Monotonic>>,
}

impl TisSlot {
    /// Adds the open segment, up to `now`, to its frequency and starts a new one at `now`.
    fn close(&mut self, now: Instant<Monotonic>) {
        let (Some(since), Some(freqs)) = (self.since, self.freqs.as_mut()) else {
            return;
        };
        let ns = (now - since).as_nanos().max(0) as u64;
        if let Some(entry) = freqs.iter_mut().find(|(khz, _)| *khz == self.cur) {
            entry.1 = entry.1.saturating_add(ns);
        }
        self.since = Some(now);
    }
}

/// The time-in-state accounting: the window is open while the mode is `powersave` and `mode`
/// is not 0.
struct Tis {
    slots: [TisSlot; SLOTS],
    cpu_slot: [u16; SLOTS],
    window: Option<Instant<Monotonic>>,
    window_ns: u64,
    /// Bumped before each probe registration.
    generation: u32,
}

impl Tis {
    fn event(&mut self, frequency: u32, cpu: u32) {
        let Some(&index) = self.cpu_slot.get(cpu as usize) else {
            return;
        };
        let Some(slot) = self.slots.get_mut(index as usize) else {
            return;
        };
        slot.seen = self.generation;
        if slot.cur == frequency {
            return;
        }
        if self.window.is_some() {
            slot.close(Instant::now());
        }
        slot.cur = frequency;
    }

    /// Opens or closes the window; true when this opened it.
    fn set_window(&mut self, open: bool) -> bool {
        let now = Instant::<Monotonic>::now();
        match (self.window, open) {
            (None, true) => {
                self.window = Some(now);
                for slot in self.slots.iter_mut().filter(|s| s.freqs.is_some()) {
                    slot.since = Some(now);
                }
                true
            }
            (Some(start), false) => {
                for slot in self.slots.iter_mut() {
                    slot.close(now);
                    slot.since = None;
                }
                self.window_ns = self
                    .window_ns
                    .saturating_add((now - start).as_nanos().max(0) as u64);
                self.window = None;
                false
            }
            _ => false,
        }
    }

    fn window_ms(&self) -> u64 {
        let open = self.window.map_or(0, |start| {
            (Instant::<Monotonic>::now() - start).as_nanos().max(0) as u64
        });
        self.window_ns.saturating_add(open) / 1_000_000
    }
}

/// The probe's data; all of its state is in `TIS`.
struct Probe;

/// Writes go through the kernel's parser (EINVAL out of range) and then apply at once.
struct Apply;

impl UintHandler for Apply {
    fn handle(request: &mut UintRequest<'_>) -> i32 {
        let write = request.is_write();
        let result = request.uint_minmax();
        if write && result == 0 {
            apply();
        }
        result
    }
}

/// What `attach` needs from a policy, read before `CTL` is taken: these queries take the
/// policy's semaphore.
struct Snapshot {
    policy: PolicyRef,
    related: CpumaskVar,
    /// The lowest related CPU: the slot index and the `N` of `policy<N>`.
    first: u32,
    /// The valid frequencies of the table, in table order.
    freqs: KVec<u32>,
    cpuinfo_max: u32,
}

impl Snapshot {
    /// `None` for a policy without a table, or one that is inactive: offline, or coming online
    /// and failed, or going away. CPUFreq sends no removal for a policy that failed before it
    /// announced it, so such a policy must not be kept.
    fn take(policy: PolicyRef) -> Result<Option<Self>> {
        let related = policy.related_cpus()?;
        let Some(first) =
            (0..SLOTS as u32).find(|&cpu| CpuId::from_u32(cpu).is_some_and(|id| related.test(id)))
        else {
            return Ok(None);
        };
        // Each step of the table takes the semaphore on its own, so a policy that went inactive
        // halfway leaves a prefix: count again afterwards and read the table anew on a mismatch.
        let mut tries = 0;
        let freqs = loop {
            tries += 1;
            if tries > 4 {
                return Err(EAGAIN);
            }
            let mut freqs = KVec::new();
            for freq in policy.freq_table() {
                freqs.push(freq, GFP_KERNEL)?;
            }
            let count = policy.frequency_count() as usize;
            if count == 0 {
                return Ok(None);
            }
            if count == freqs.len() {
                break freqs;
            }
        };
        let cpuinfo_max = policy.cpuinfo_max_freq();
        Ok(Some(Self {
            policy,
            related,
            first,
            freqs,
            cpuinfo_max,
        }))
    }
}

struct AttachWork;

impl DelayedWorkFn for AttachWork {
    fn run(&self, _: &WorkContext<'_>) {
        attach_all();
    }
}

/// Follows policies: a new one is attached from a work item, a removed one detached at once.
struct Policies {
    attach: DelayedWork<AttachWork>,
}

impl PolicyObserver for Policies {
    fn create(&self, _: &Policy<'_>) {
        // The policy's semaphore is held for writing here: attach from process context later.
        self.attach.schedule(0);
    }

    fn remove(&self, policy: &Policy<'_>) {
        let detached = match CTL.lock() {
            Ok(mut ctl) => {
                ctl.removals = ctl.removals.wrapping_add(1);
                detach(&mut ctl, policy)
            }
            Err(_) => None,
        };
        // Removes the files (waiting for readers, which take only TIS), then the request and the
        // policy reference, which CPUFreq waits for before it frees the policy.
        drop(detached);
    }
}

/// Recomputes on each change of the power mode.
struct PowerModeWatch;

impl state::Observer for PowerModeWatch {
    fn changed(&self, _: &state::Event) {
        if let Ok(mut ctl) = CTL.lock() {
            recompute(&mut ctl);
        }
    }
}

/// The per-policy file data: the slot index.
#[derive(Clone, Copy)]
struct SlotFiles(usize);

/// Detaches the probe when init fails after attaching it.
struct ProbeGuard;

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        if let Ok(mut hook) = HOOK.lock() {
            drop(hook.take());
            PROBE_ON.store(false, Ordering::Relaxed);
        }
    }
}

static MODE_MAX: u32 = 2;
static PCT_MAX: u32 = 100;

lunar::sysctl! {
    SYSCTLS {
        path: (c"power", c"cpufreq_mode"),
        mode: u32 {
            default: 1,
            min: zero,
            max: &MODE_MAX,
            handler: Apply,
        },
        powersave_cap_pct: u32 {
            default: ffi::DEFAULT_CAP_PCT,
            min: zero,
            max: &PCT_MAX,
            handler: Apply,
        },
    },
}

static POWERSAVE_ENTRIES: AtomicU64 = AtomicU64::new(0);
static QOS_UPDATES: AtomicU64 = AtomicU64::new(0);
static QOS_ERRORS: AtomicU64 = AtomicU64::new(0);
static POLICIES: AtomicU32 = AtomicU32::new(0);
static CAP_KHZ: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];

static CTL: StaticMutex<Ctl> = StaticMutex::new(Ctl {
    slots: [const { None }; SLOTS],
    cpu_slot: [NONE; SLOTS],
    dir: None,
    removals: 0,
    seeded: 0,
});

static TIS: StaticSpin<Tis, true> = StaticSpin::new(Tis {
    slots: [const {
        TisSlot {
            freqs: None,
            cur: 0,
            seen: 0,
            since: None,
        }
    }; SLOTS],
    cpu_slot: [NONE; SLOTS],
    window: None,
    window_ns: 0,
    generation: 0,
});

static PROBE: Probe = Probe;

/// The probe registration, present while `mode` is not 0.
static HOOK: StaticMutex<Option<Registration<cpu_frequency::Hook>>> = StaticMutex::new(None);

/// Whether the probe is registered; without it no time is recorded, since no change is seen.
static PROBE_ON: AtomicBool = AtomicBool::new(false);

static FILES: [SlotFiles; SLOTS] = slot_files();

static STATS_DATA: () = ();

/// Follows every frequency change of every CPU.
#[lunar::hook(cpu_frequency)]
fn cpu_frequency(_: &Probe, frequency: u32, cpu: u32) {
    TIS.with(|tis| tis.event(frequency, cpu));
}

/// Registers or unregisters the probe to match `mode`. Never call it under `CTL`.
fn sync_probe() {
    let Ok(mut hook) = HOOK.lock() else {
        return;
    };
    let want = SYSCTLS.mode.get() != 0;
    if want && hook.is_none() {
        // Frequencies recorded before this registration may be stale: let seed() replace them.
        TIS.with(|tis| tis.generation = tis.generation.wrapping_add(1));
        match cpu_frequency::register(&PROBE) {
            Ok(registration) => *hook = Some(registration),
            Err(e) => pr_err!("cannot attach the cpu_frequency probe: {:?}\n", e),
        }
    } else if !want {
        // Unregistering waits until no CPU runs the probe; HOOK is no lock the probe takes.
        drop(hook.take());
    }
    PROBE_ON.store(hook.is_some(), Ordering::Relaxed);
}

/// The highest table frequency at most `max * pct / 100` kHz, else the lowest one.
fn cap_for(freqs: &[u32], max: u32, pct: u32) -> u32 {
    let limit = (u64::from(max) * u64::from(pct) / 100) as u32;
    let below = freqs.iter().copied().filter(|&freq| freq <= limit).max();
    below.or_else(|| freqs.iter().copied().min()).unwrap_or(0)
}

/// Sets the policy's last known frequency to its current one, unless the probe has seen a
/// change since it was registered: an event is newer than `policy->cur`, which CPUFreq updates
/// after the event. Process context, without `TIS` held; takes no policy semaphore.
fn seed(index: usize, policy: &PolicyRef) {
    let cur = policy.cur_freq();
    if cur == 0 {
        return;
    }
    TIS.with(|tis| {
        let open = tis.window.is_some();
        let generation = tis.generation;
        let slot = &mut tis.slots[index];
        if slot.seen != generation && slot.cur != cur {
            if open {
                slot.close(Instant::now());
            }
            slot.cur = cur;
        }
    });
}

/// Applies `mode`, `powersave_cap_pct` and the power mode to every attached policy.
fn recompute(ctl: &mut Ctl) {
    let mode = SYSCTLS.mode.get();
    let pct = SYSCTLS.powersave_cap_pct.get();
    let powersave = matches!(state::power_mode(), PowerMode::Powersave);
    let window = mode != 0 && powersave && PROBE_ON.load(Ordering::Relaxed);
    // Only CTL holders open or close the window. Before it opens, and after each new probe
    // registration, refresh each policy's frequency, which went stale while the probe was off.
    let stale = TIS.with(|tis| {
        (tis.window.is_none() || ctl.seeded != tis.generation).then_some(tis.generation)
    });
    if let Some(generation) = stale.filter(|_| window) {
        for (index, slot) in ctl.slots.iter().enumerate() {
            if let Some(slot) = slot {
                seed(index, slot.request.policy());
            }
        }
        ctl.seeded = generation;
    }
    if TIS.with(|tis| tis.set_window(window)) {
        POWERSAVE_ENTRIES.fetch_add(1, Ordering::Relaxed);
    }
    let enforce = mode == 2 && powersave && pct > 0;
    for (index, slot) in ctl.slots.iter_mut().enumerate() {
        let Some(slot) = slot else {
            continue;
        };
        let cap = if enforce {
            cap_for(&slot.freqs, slot.cpuinfo_max, pct)
        } else {
            0
        };
        if cap != slot.cap {
            let value = if cap == 0 {
                QOS_MAX_DEFAULT
            } else {
                cap as i32
            };
            match slot.request.update(value) {
                Ok(_) => {
                    slot.cap = cap;
                    QOS_UPDATES.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => {
                    QOS_ERRORS.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        CAP_KHZ[index].store(slot.cap, Ordering::Relaxed);
    }
}

fn apply() {
    sync_probe();
    if let Ok(mut ctl) = CTL.lock() {
        recompute(&mut ctl);
    }
}

/// Attaches one policy into its slot, unless that slot is taken.
fn attach(ctl: &mut Ctl, policy: Snapshot) -> Result {
    let index = policy.first as usize;
    if ctl.slots[index].is_some() {
        return Ok(());
    }
    let mut tis_freqs = KVec::with_capacity(policy.freqs.len(), GFP_KERNEL)?;
    for &freq in policy.freqs.iter() {
        tis_freqs.push((freq, 0), GFP_KERNEL)?;
    }
    let dir = ctl.dir.as_ref().ok_or(ENODEV)?;
    let name = CString::try_from_fmt(fmt!("policy{}", policy.first))?;
    let kobj = KObj::new(&name, Parent::Kobj(dir))?;
    let files = Group::<PolicyFiles>::new(&kobj, &FILES[index])?;
    let request = policy
        .policy
        .into_request(Limit::Maximum, QOS_MAX_DEFAULT)
        .inspect_err(|_| {
            QOS_ERRORS.fetch_add(1, Ordering::Relaxed);
        })?;
    let mut cpus = [false; SLOTS];
    for (cpu, member) in cpus.iter_mut().enumerate() {
        *member = CpuId::from_u32(cpu as u32).is_some_and(|id| policy.related.test(id));
    }
    // Publish the slot to the probe first, then sample the frequency: a change in between is
    // either the probe's event or already in the sample.
    TIS.with(|tis| {
        let since = tis.window.map(|_| Instant::now());
        tis.slots[index] = TisSlot {
            freqs: Some(tis_freqs),
            cur: 0,
            seen: tis.generation.wrapping_sub(1),
            since,
        };
        for (cpu, _) in cpus.iter().enumerate().filter(|(_, m)| **m) {
            tis.cpu_slot[cpu] = index as u16;
        }
    });
    seed(index, request.policy());
    for (cpu, _) in cpus.iter().enumerate().filter(|(_, m)| **m) {
        ctl.cpu_slot[cpu] = index as u16;
    }
    ctl.slots[index] = Some(Slot {
        _files: files,
        _kobj: kobj,
        request,
        freqs: policy.freqs,
        cpuinfo_max: policy.cpuinfo_max,
        cap: 0,
    });
    POLICIES.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// Attaches the policy of `cpu` unless it is attached. Its details are read without `CTL`; a
/// removal in between may be this policy's (whose callback then found no slot), so then it
/// starts over.
fn attach_cpu(cpu: u32) {
    loop {
        let removals = match CTL.lock() {
            Ok(ctl) if ctl.cpu_slot[cpu as usize] == NONE => ctl.removals,
            _ => return,
        };
        let Some(policy) = PolicyRef::get(cpu) else {
            return;
        };
        let policy = match Snapshot::take(policy) {
            Ok(Some(policy)) => policy,
            Ok(None) => return,
            Err(e) => {
                pr_err!("cannot read the policy of CPU {}: {:?}\n", cpu, e);
                return;
            }
        };
        let Ok(mut ctl) = CTL.lock() else {
            return;
        };
        if ctl.removals != removals {
            continue;
        }
        if let Err(e) = attach(&mut ctl, policy) {
            pr_err!("cannot attach the policy of CPU {}: {:?}\n", cpu, e);
        }
        return;
    }
}

/// Attaches every policy that is not attached yet. Process context.
fn attach_all() {
    for cpu in lunar::cpu::possible_cpus() {
        if (cpu as usize) < SLOTS {
            attach_cpu(cpu);
        }
    }
    // Also at init with no policy yet, so that a powersave mode already set opens the window.
    if let Ok(mut ctl) = CTL.lock() {
        recompute(&mut ctl);
    }
}

/// Detaches the slot of `policy`; the caller drops the result without `CTL` held.
fn detach(ctl: &mut Ctl, policy: &Policy<'_>) -> Option<(Slot, Option<KVec<(u32, u64)>>)> {
    let index = ctl.slots.iter().position(|s| {
        s.as_ref()
            .is_some_and(|s| policy.same_as(s.request.policy()))
    })?;
    let slot = ctl.slots[index].take()?;
    for owner in ctl.cpu_slot.iter_mut().filter(|s| **s == index as u16) {
        *owner = NONE;
    }
    let freqs = TIS.with(|tis| {
        for owner in tis.cpu_slot.iter_mut().filter(|s| **s == index as u16) {
            *owner = NONE;
        }
        let slot = &mut tis.slots[index];
        slot.cur = 0;
        slot.since = None;
        slot.freqs.take()
    });
    CAP_KHZ[index].store(0, Ordering::Relaxed);
    POLICIES.fetch_sub(1, Ordering::Relaxed);
    Some((slot, freqs))
}

const fn slot_files() -> [SlotFiles; SLOTS] {
    let mut files = [SlotFiles(0); SLOTS];
    let mut index = 0;
    while index < SLOTS {
        files[index] = SlotFiles(index);
        index += 1;
    }
    files
}

fn show_cap(files: &SlotFiles, out: &mut SysfsBuf<'_>) -> Result<usize> {
    out.write_fmt(fmt!("{}\n", CAP_KHZ[files.0].load(Ordering::Relaxed)))
}

fn show_time_in_state(files: &SlotFiles, out: &mut SysfsBuf<'_>) -> Result<usize> {
    TIS.with(|tis| {
        let open = tis.window.is_some();
        let slot = &mut tis.slots[files.0];
        if open {
            slot.close(Instant::now());
        }
        for (khz, ns) in slot.freqs.iter().flat_map(|f| f.iter()) {
            out.write_fmt(fmt!("{} {}\n", khz, ns / 1_000_000))?;
        }
        Ok(out.len())
    })
}

fn show_stats(_: &(), out: &mut SysfsBuf<'_>) -> Result<usize> {
    let powersave_ms = TIS.with(|tis| tis.window_ms());
    out.write_fmt(fmt!(
        "powersave_entries {}\npowersave_ms {}\nqos_updates {}\nqos_errors {}\npolicies {}\n",
        POWERSAVE_ENTRIES.load(Ordering::Relaxed),
        powersave_ms,
        QOS_UPDATES.load(Ordering::Relaxed),
        QOS_ERRORS.load(Ordering::Relaxed),
        POLICIES.load(Ordering::Relaxed),
    ))?;
    Ok(out.len())
}

lunar::sysfs! {
    PolicyFiles: SlotFiles {
        cap_khz {
            perm: root_read,
            show: show_cap,
        },
        powersave_time_in_state {
            perm: root_read,
            show: show_time_in_state,
        },
    },
}

lunar::sysfs! {
    StatsFiles {
        stats {
            perm: root_read,
            show: show_stats,
        },
    },
}

/// Built in, never unloaded; the fields are dropped (in this order) only when init fails.
struct CpufreqMode {
    _policies: PolicyNotifier<Policies>,
    _power_mode: state::Registration<PowerModeWatch>,
    _probe: ProbeGuard,
    _sysctls: lunar::sysctl::Registration<2>,
    _stats: Group<StatsFiles>,
    _dir: stats::Dir,
}

impl Module for CpufreqMode {
    fn init(_module: &'static ThisModule) -> Result<Self> {
        CTL.init(c"cpufreq_mode_ctl")?;
        TIS.init(c"cpufreq_mode_tis")?;
        HOOK.init(c"cpufreq_mode_hook")?;
        let dir = stats::Dir::get(c"power", c"cpufreq_mode")?;
        let kobj = dir.kobj()?;
        let stats = Group::<StatsFiles>::new(&kobj, &STATS_DATA)?;
        // Dropped after the sysctls on failure, so that no mode write registers the probe again.
        let probe = ProbeGuard;
        let sysctls = SYSCTLS.register()?;
        let power_mode = state::subscribe(Topic::PowerMode, PowerModeWatch)?;
        sync_probe();
        // Published last, so that only the notifier failure below has to take it back.
        CTL.lock()?.dir = Some(kobj);
        let policies = DelayedWork::new(AttachWork, None)
            .and_then(|attach| PolicyNotifier::new(Policies { attach }))
            .inspect_err(|_| {
                if let Ok(mut ctl) = CTL.lock() {
                    ctl.dir = None;
                }
            })?;
        // Policies created before the notifier: attach them now; later ones come from create.
        attach_all();
        Ok(Self {
            _policies: policies,
            _power_mode: power_mode,
            _probe: probe,
            _sysctls: sysctls,
            _stats: stats,
            _dir: dir,
        })
    }
}

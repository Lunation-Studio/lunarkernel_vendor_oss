// SPDX-License-Identifier: GPL-2.0
//! Popsicle powersave, with counted policies, owned QoS requests and drained sysfs/work lifetimes.
#![forbid(unsafe_code)]
use kernel::c_str;
use lunar::{
    cpufreq::{
        Limit,
        PolicyRef,
        Request, //
    },
    parse::Input,
    prelude::*,
    sync::StaticMutex,
    sysfs::{
        Group,
        KObj,
        Parent,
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
    type: Powersave,
    name: "powersave",
    authors: ["LunarKernel Developers"],
    description: "Xiaomi powersave frequency-index limits, in Rust",
    license: "GPL",
}

struct Cpu {
    id: u32,
    index: usize,
    table: KVec<u32>,
    request: Request,
}

struct State {
    boost: u32,
    text: [u8; 128],
    text_len: usize,
    boosted: bool,
    limit_valid: bool,
    cpus: [Option<Cpu>; 32],
    queue: Option<Queue>,
}

static STATE: StaticMutex<State> = StaticMutex::new(State {
    boost: 0,
    text: [0; 128],
    text_len: 0,
    boosted: false,
    limit_valid: false,
    cpus: [const { None }; 32],
    queue: None,
});

static FILES: StaticMutex<Option<Group<Attrs>>> = StaticMutex::new(None);
static DATA: () = ();

fn locked<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().expect("powersave initialized"))
}

fn make_cpu(id: u32) -> Result<Cpu> {
    let policy = PolicyRef::get(id).ok_or_else(|| {
        pr_err!("../soc-repo/drivers/mihw/powersave/soc_policy_control.c init_soc_policy_control: cpufreq_cpu_get failed for CPU {}\n", id);
        ENODEV
    })?;
    let count = policy.frequency_count();
    if count == 0 {
        return Err(ENODEV);
    }
    let mut table = KVec::with_capacity(count as usize, GFP_KERNEL).inspect_err(|_| {
        pr_err!("../soc-repo/drivers/mihw/powersave/soc_policy_control.c init_soc_policy_control: kmalloc_array failed for CPU {}\n", id);
    })?;
    let mut ceiling = u32::MAX;
    for _ in 0..count {
        let mut next = 0;
        for n in 0..count {
            let freq = policy.frequency(n);
            if freq < ceiling && freq > next {
                next = freq;
            }
        }
        // Retain stock duplicate-frequency zero tails and their index arithmetic.
        table.push(next, GFP_KERNEL)?;
        ceiling = next;
    }
    let request = policy.into_request(Limit::Maximum, table[0] as i32).inspect_err(|error| {
        pr_err!("../soc-repo/drivers/mihw/powersave/soc_policy_control.c init_soc_policy_control: Failed to add freq constraint for CPU {} ({})\n", id, error.to_errno());
    })?;
    Ok(Cpu {
        id,
        index: 0,
        table,
        request,
    })
}

fn prepare(state: &mut State) -> Result {
    for id in lunar::cpu::possible_cpus().filter(|&id| id < 32) {
        state.cpus[id as usize] = Some(make_cpu(id)?);
    }
    state.queue = Some(Queue::ordered(c_str!("powersave_wq"), 0x18).map_err(|_| EFAULT)?);
    Ok(())
}

fn start() -> Result {
    locked(prepare)?;
    let kobj = KObj::new(c_str!("powersave"), Parent::Root).inspect_err(|_| {
        pr_err!("../soc-repo/drivers/mihw/powersave/powersave_main.c init_ps_core: kobject_create_and_add err");
    })?;
    let group = Group::<Attrs>::new(&kobj, &DATA).inspect_err(|error| {
        pr_err!("../soc-repo/drivers/mihw/powersave/powersave_main.c init_ps_core: sysfs_create_groups err: {}", error.to_errno());
    })?;
    *FILES.lock()? = Some(group);
    Ok(())
}

fn stop() {
    // Removal/draining runs outside every data lock needed by callbacks.
    let files = FILES.lock().expect("files initialized").take();
    drop(files);
    let queue = locked(|state| state.queue.take());
    drop(queue);
    locked(|state| {
        // The queue is drained, so no message changes the boost mode any more.
        #[cfg(CONFIG_LUNAR_CORE_BOOST)]
        if state.boosted && state.limit_valid {
            lunar::core::boost::revoke_global(lunar::core::boost::Global::Powersave);
        }
        for slot in &mut state.cpus {
            *slot = None;
        }
    });
}

fn queue_message(state: &State, kind: u32, boosted: bool, rates: [u32; 8]) {
    if let Some(queue) = &state.queue {
        let _ = queue.spawn(GFP_ATOMIC, move || run_message(kind, boosted, &rates));
    }
}

fn parse_rates(input: &[u8]) -> [u32; 8] {
    let mut rates = [100; 8];
    let mut pos = 0;
    while pos + 3 <= input.len() {
        if &input[pos..pos + 3] != b"cpu" {
            pos += 1;
            continue;
        }
        pos += 3;
        let Some(&digit) = input.get(pos) else {
            break;
        };
        pos += 1;
        while input.get(pos) == Some(&b' ') {
            pos += 1;
        }
        let start = pos;
        let mut rate = 0u32;
        while let Some(&byte) = input.get(pos) {
            if !byte.is_ascii_digit() {
                break;
            }
            rate = rate.wrapping_mul(10).wrapping_add((byte - b'0') as u32);
            pos += 1;
        }
        // Deviation: ignore malformed CPU bytes instead of corrupting the stack.
        if (b'0'..=b'7').contains(&digit) {
            rates[(digit - b'0') as usize] = rate;
        }
        // Stock resumes strstr at the start of the number, not its end.
        pos = start;
    }
    let mut visited = 0u32;
    for id in 0..8 {
        if visited & (1 << id) != 0 {
            continue;
        }
        let Some(policy) = PolicyRef::get(id) else {
            continue;
        };
        let mask = policy.related_low32() & 0xff;
        visited |= mask | (1 << id);
        if mask == 0 {
            continue;
        }
        let first = mask.trailing_zeros() as usize;
        // Deviation: actual mask membership and guaranteed forward progress fix
        // the stock non-contiguous-mask loop/OOB. Contiguous policies are identical.
        for peer in first + 1..8 {
            if mask & (1 << peer) != 0 && rates[peer] == 100 {
                rates[peer] = rates[first];
            }
        }
    }
    rates
}

fn show_value(_: &(), index: usize, output: &mut SysfsBuf<'_>) -> Result<usize> {
    match index {
        0 => output.write_fmt(format_args!("{}\n", locked(|state| state.boost as i32))),
        1 => Ok(locked(|state| {
            output.write_bytes(&state.text[..state.text_len])
        })),
        _ => Err(EIO),
    }
}

fn store_value(_: &(), index: usize, bytes: &[u8]) -> Result<usize> {
    match index {
        0 => {
            let input = Input::new(bytes)?;
            let value = lunar::parse::kstrtouint(input.cstr(), 10).map_err(|_| EINVAL)?;
            locked(|state| {
                state.boost = value;
                queue_message(state, 2, value == 1, [0; 8]);
            });
            Ok(bytes.len())
        }
        1 => {
            let input = Input::new(bytes)?;
            let input = input.bytes();
            locked(|state| {
                state.text_len = input.len().min(127);
                state.text.fill(0);
                state.text[..state.text_len].copy_from_slice(&input[..state.text_len]);
                let rates = parse_rates(input);
                queue_message(state, 1, false, rates);
            });
            Ok(input.len())
        }
        _ => Err(EIO),
    }
}

lunar::kobj_attrs! {
    group Attrs for () via (show_value, store_value) {
        boost: rw(0),
        limit_buf: rw(1),
    }
}

fn run_message(kind: u32, boosted: bool, rates: &[u32; 8]) {
    locked(|state| {
        #[cfg(CONFIG_LUNAR_CORE_BOOST)]
        let held = state.boosted && state.limit_valid;
        if kind == 1 {
            state.limit_valid = false;
            for cpu in state.cpus.iter_mut().rev().flatten() {
                // Deviation: CPUs above the stock eight-element command ABI
                // stay at their existing maximum instead of taking an array trap.
                let Some(&rate) = rates.get(cpu.id as usize) else {
                    continue;
                };
                let max = (cpu.table.len() - 1) as u32;
                cpu.index = if rate >= 100 {
                    0
                } else {
                    max.wrapping_mul(100 - rate) as usize / 100
                };
                state.limit_valid |= cpu.index != 0;
                if !state.boosted {
                    if let Some(&freq) = cpu.table.get(cpu.index) {
                        let _ = cpu.request.update(freq as i32);
                    }
                }
            }
        } else if kind == 2 && state.boosted != boosted {
            state.boosted = boosted;
            if state.limit_valid {
                for cpu in state.cpus.iter_mut().rev().flatten() {
                    if cpu.index < cpu.table.len() {
                        let _ = cpu
                            .request
                            .update(cpu.table[if boosted { 0 } else { cpu.index }] as i32);
                    }
                }
            }
        }
        // Boost mode lifts the caps only while a limit applies.
        #[cfg(CONFIG_LUNAR_CORE_BOOST)]
        report_boost(held, state.boosted && state.limit_valid);
    });
}

/// Reports a change of the effective boost mode to core/boost.
#[cfg(CONFIG_LUNAR_CORE_BOOST)]
fn report_boost(before: bool, after: bool) {
    if after && !before {
        lunar::core::boost::grant_global(lunar::core::boost::Global::Powersave, 1);
    } else if before && !after {
        lunar::core::boost::revoke_global(lunar::core::boost::Global::Powersave);
    }
}

struct Retry;

impl DelayedWorkFn for Retry {
    fn run(&self, context: &WorkContext<'_>) {
        if let Err(error) = start() {
            stop();
            if error == ENODEV {
                context.schedule(1250);
            }
        }
    }
}

struct Powersave {
    retry: Option<DelayedWork<Retry>>,
}

impl kernel::Module for Powersave {
    fn init(_: &'static ThisModule) -> Result<Self> {
        STATE.init(c_str!("powersave_state"))?;
        FILES.init(c_str!("powersave_files"))?;
        let retry = DelayedWork::new(Retry, None)?;
        match start() {
            Ok(()) => Ok(Self { retry: Some(retry) }),
            Err(error) => {
                stop();
                if error == ENODEV && !cfg!(MODULE) {
                    retry.schedule(1250);
                    Ok(Self { retry: Some(retry) })
                } else {
                    Err(ENOMEM)
                }
            }
        }
    }
}

impl Drop for Powersave {
    fn drop(&mut self) {
        drop(self.retry.take());
        stop();
    }
}

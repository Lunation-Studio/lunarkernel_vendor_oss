// SPDX-License-Identifier: GPL-2.0-only

//! The attributes of each cluster's existing core_ctl directory.
#![deny(unsafe_code)]
use core::ffi::CStr;
use lunar::{
    prelude::*,
    sysfs::{
        cpu::Attribute,
        SysfsBuf, //
    }, //
};

use super::{
    busy_pct,
    env,
    param_changed,
    Cluster,
    Relaxed, //
    CLUSTER_CPUS,
    CLUSTER_STATE, //
};

pub(crate) const ATTR_COUNT: usize = 18;

const ATTRS: [Attr; ATTR_COUNT] = [
    Attr::Min,
    Attr::MinPartial,
    Attr::Max,
    Attr::Offline,
    Attr::Up,
    Attr::Down,
    Attr::Tasks,
    Attr::Enable,
    Attr::Need,
    Attr::Active,
    Attr::Global,
    Attr::NotPreferred,
    Attr::RunMask,
    Attr::MisfitMask,
    Attr::MisfitMin,
    Attr::AssistMask,
    Attr::AssistMisfitMask,
    Attr::AssistMisfitMin,
];

#[derive(Clone, Copy)]
enum Attr {
    Min,
    MinPartial,
    Max,
    Offline,
    Up,
    Down,
    Tasks,
    Enable,
    Need,
    Active,
    Global,
    NotPreferred,
    RunMask,
    MisfitMask,
    MisfitMin,
    AssistMask,
    AssistMisfitMask,
    AssistMisfitMin,
}

pub(crate) static ATTRIBUTES: [Attribute; ATTRS.len()] = [
    Attribute::new(c"min_cpus", Perm::DEFAULT),
    Attribute::new(c"min_partial_cpus", Perm::DEFAULT),
    Attribute::new(c"max_cpus", Perm::DEFAULT),
    Attribute::new(c"offline_delay_ms", Perm::DEFAULT),
    Attribute::new(c"busy_up_thres", Perm::DEFAULT),
    Attribute::new(c"busy_down_thres", Perm::DEFAULT),
    Attribute::new(c"task_thres", Perm::DEFAULT),
    Attribute::new(c"enable", Perm::DEFAULT),
    Attribute::new(c"need_cpus", Perm::READ_ONLY),
    Attribute::new(c"active_cpus", Perm::READ_ONLY),
    Attribute::new(c"global_state", Perm::READ_ONLY),
    Attribute::new(c"not_preferred", Perm::DEFAULT),
    Attribute::new(c"nrrun_cpu_mask", Perm::DEFAULT),
    Attribute::new(c"nrrun_cpu_misfit_mask", Perm::DEFAULT),
    Attribute::new(c"nrrun_cpu_min_misfit", Perm::DEFAULT),
    Attribute::new(c"assist_cpu_mask", Perm::DEFAULT),
    Attribute::new(c"assist_cpu_misfit_mask", Perm::DEFAULT),
    Attribute::new(c"assist_cpu_min_misfit", Perm::DEFAULT),
];

pub(crate) fn show(index: usize, id: usize, out: &mut SysfsBuf<'_>) -> Result<usize> {
    let cluster = CLUSTER_STATE.get(index).ok_or(EIO)?;
    let attr = *ATTRS.get(id).ok_or(EIO)?;
    let num_cpus = cluster.num_cpus.load(Relaxed);
    let value = match attr {
        Attr::Min => cluster.min_cpus.load(Relaxed),
        Attr::MinPartial => cluster.min_partial_cpus.load(Relaxed),
        Attr::Max => cluster.max_cpus.load(Relaxed),
        Attr::Offline => cluster.offline_delay_ms.load(Relaxed),
        Attr::Tasks => cluster.task_thres.load(Relaxed),
        Attr::Enable => u32::from(cluster.enable.load(Relaxed)),
        Attr::Need => cluster.need_cpus.load(Relaxed),
        Attr::Active => cluster.active(),
        Attr::MisfitMin => cluster.nrrun_min_misfit.load(Relaxed),
        Attr::AssistMisfitMin => cluster.assist_min_misfit.load(Relaxed),
        Attr::Up | Attr::Down => {
            let thresholds = if matches!(attr, Attr::Up) {
                &cluster.up
            } else {
                &cluster.down
            };
            for value in thresholds.iter().take(num_cpus as usize) {
                write!(out, "{} ", value.load(Relaxed)).map_err(|_| EIO)?;
            }
            return out.write_fmt(format_args!("\n"));
        }
        Attr::NotPreferred => {
            let start = cluster.first_cpu.load(Relaxed) as usize;
            let state = env::lock();
            for cpu in state.cpus.iter().skip(start).take(num_cpus as usize) {
                write!(out, "{} ", u32::from(cpu.not_preferred)).map_err(|_| EIO)?;
            }
            return out.write_fmt(format_args!("\n"));
        }
        Attr::Global => return show_global(out),
        Attr::RunMask | Attr::MisfitMask | Attr::AssistMask | Attr::AssistMisfitMask => {
            let mask = mask_slot(cluster, attr)?.load(Relaxed);
            return out.write_fmt(format_args!("0x{mask:x}\n"));
        }
    };
    out.write_fmt(format_args!("{value}\n"))
}

fn show_global(out: &mut SysfsBuf<'_>) -> Result<usize> {
    let state = env::lock_irq();
    for cpu in env::possible() {
        let Some(data) = state.cpus.get(cpu as usize) else {
            continue;
        };
        let Some((cluster, runtime)) = data
            .cluster
            .and_then(|index| CLUSTER_STATE.get(index).zip(state.clusters.get(index)))
        else {
            continue;
        };
        if !cluster.inited.load(Relaxed) {
            continue;
        }
        out.write_fmt(format_args!(
            concat!(
                "CPU{}\n",
                "\tCPU: {}\n",
                "\tOnline: {}\n",
                "\tPaused: {} Partial Paused: {}\n",
                "\tFirst CPU: {}\n",
                "\tBusy%: {}\n",
                "\tIs busy: {}\n",
                "\tNot preferred: {}\n",
                "\tNr running: {}\n",
                "\tActive CPUs: {}\n",
                "\tNeed CPUs: {}\n",
                "\tCluster paused CPUs: {}\n",
                "\tBoost: {}\n",
            ),
            cpu,
            cpu,
            u32::from(env::online().has(cpu)),
            u32::from(env::halted().has(cpu)),
            u32::from(env::part_halted().has(cpu)),
            cluster.first_cpu.load(Relaxed),
            busy_pct(cpu),
            u32::from(data.busy),
            u32::from(data.not_preferred),
            runtime.nrrun as u32,
            cluster.active(),
            cluster.need_cpus.load(Relaxed),
            cluster.paused(),
            cluster.boost.load(Relaxed)
        ))?;
    }
    Ok(out.len())
}

fn mask_slot(cluster: &Cluster, attr: Attr) -> Result<&core::sync::atomic::AtomicU64> {
    match attr {
        Attr::RunMask => Ok(&cluster.nrrun_mask),
        Attr::MisfitMask => Ok(&cluster.nrrun_misfit_mask),
        Attr::AssistMask => Ok(&cluster.assist_mask),
        Attr::AssistMisfitMask => Ok(&cluster.assist_misfit_mask),
        _ => Err(EIO),
    }
}

pub(crate) fn store(index: usize, id: usize, input: &CStr) -> Result {
    let cluster = CLUSTER_STATE.get(index).ok_or(EIO)?;
    let attr = *ATTRS.get(id).ok_or(EIO)?;
    let num_cpus = cluster.num_cpus.load(Relaxed);
    match attr {
        Attr::Need | Attr::Active | Attr::Global => return Err(EIO),
        Attr::RunMask | Attr::MisfitMask | Attr::AssistMask | Attr::AssistMisfitMask => {
            // The parse buffer is shared by the four mask attributes. Hold the state
            // lock from the parse to the store so that a concurrent write to another
            // mask cannot replace the value in between.
            let _state = env::lock();
            env::parse_mask(input)?;
            mask_slot(cluster, attr)?.store(env::mask_scratch().0, Relaxed);
            drop(_state);
            return Ok(());
        }
        Attr::Up | Attr::Down | Attr::NotPreferred => {
            let mut values = [0u32; CLUSTER_CPUS];
            let count = env::parse_list(input, &mut values);
            if matches!(attr, Attr::NotPreferred) {
                if count as u32 != num_cpus {
                    return Err(EINVAL);
                }
                let mut state = env::lock();
                let start = cluster.first_cpu.load(Relaxed) as usize;
                let mut preferred = 0;
                for (offset, value) in values.into_iter().take(num_cpus as usize).enumerate() {
                    if let Some(cpu) = state.cpus.get_mut(start + offset) {
                        cpu.not_preferred = value != 0;
                    }
                    preferred += u32::from(value != 0);
                }
                if let Some(runtime) = state.clusters.get_mut(index) {
                    runtime.nr_not_preferred = preferred;
                }
                return Ok(());
            }
            if count != 1 && count as u32 != num_cpus {
                return Err(EINVAL);
            }
            let thresholds = if matches!(attr, Attr::Up) {
                &cluster.up
            } else {
                &cluster.down
            };
            let first = values.first().copied().unwrap_or(0);
            for (threshold, value) in thresholds.iter().zip(values).take(num_cpus as usize) {
                threshold.store(if count == 1 { first } else { value }, Relaxed);
            }
        }
        _ => {
            let value = env::parse_value(input)?;
            match attr {
                Attr::Min => cluster.min_cpus.store(value.min(num_cpus), Relaxed),
                Attr::MinPartial => cluster.min_partial_cpus.store(value.min(num_cpus), Relaxed),
                Attr::Max => cluster.max_cpus.store(value.min(num_cpus), Relaxed),
                Attr::Offline => cluster.offline_delay_ms.store(value, Relaxed),
                Attr::MisfitMin => cluster.nrrun_min_misfit.store(value, Relaxed),
                Attr::AssistMisfitMin => cluster.assist_min_misfit.store(value, Relaxed),
                Attr::Tasks => {
                    if value < num_cpus {
                        return Err(EINVAL);
                    }
                    cluster.task_thres.store(value, Relaxed);
                }
                Attr::Enable => {
                    let enabled = value != 0;
                    if enabled == cluster.enable.load(Relaxed) {
                        return Ok(());
                    }
                    cluster.enable.store(enabled, Relaxed);
                }
                _ => return Err(EIO),
            }
        }
    }
    param_changed(index, cluster);
    if matches!(attr, Attr::MinPartial) {
        env::set_haltable(cluster.mask(), cluster.min_partial_cpus.load(Relaxed) != 0);
    }
    Ok(())
}

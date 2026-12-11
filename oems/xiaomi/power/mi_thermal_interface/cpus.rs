// SPDX-License-Identifier: GPL-2.0
//! CPU frequency caps: the cpufreq tables and the QoS requests that the cpu_limits node sets.

use lunar::{
    cpufreq::{
        Limit,
        PolicyRef,
        Request, //
    },
    prelude::*, //
};

use crate::mailbox::State;

pub(crate) struct Cpu {
    pub(crate) id: u32,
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

pub(crate) fn cpu_limit(state: &mut State, id: u32, frequency: u32) {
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

pub(crate) fn init_cpus(state: &mut State) -> bool {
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

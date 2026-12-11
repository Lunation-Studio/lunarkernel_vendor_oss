// SPDX-License-Identifier: GPL-2.0-only

//! The energy model of CFS placement: the cost of the frequency that a utilization asks of a
//! cluster, the energy that the performance domains would spend with a task on a CPU, and the
//! cost tables of the clusters.

use lunar::{
    em::Pd,
    ffi::{
        c_int,
        c_uint,
        c_ulong, //
    },
    sync::rcu,
    task::Task, //
};

use super::{
    possible,
    task_util, //
};
use crate::avg;
use crate::ffi::{
    boost,
    cfs::{
        self as ffi,
        EnergyOutput,
        Mask,
        PerfDomain,
        RootDomain,
        Wts, //
    },
    lb::{
        self,
        Cpu, //
    }, //
};

/// The busy time of the previous window of each CPU that the search visited.
type Prs = [u64; ffi::WALT_NR_CPUS as usize];

/// C `mult_frac(x, n, d)` in unsigned long arithmetic: `x * n / d` with the quotient and the
/// remainder of `x / d` multiplied apart.
#[inline(always)]
fn mult_frac(x: usize, n: usize, d: usize) -> usize {
    let quotient = x / d;
    let remainder = x % d;
    quotient
        .wrapping_mul(n)
        .wrapping_add(remainder.wrapping_mul(n) / d)
}

/// C `create_freq_to_cost_pd(pd)`: the cluster of the domain's first CPU takes the costs of the
/// SoC table, or the energy model's when the model has more performance states than the table.
fn create_freq_to_cost_pd(pd: &Pd, rcu: &rcu::Guard) {
    // An empty span: C reads past the per-CPU data.
    let Some(cpu) = possible(Mask::of(pd.span()).first()) else {
        return;
    };
    let id = cpu.cluster_id() as usize;
    let states = pd.states(rcu);
    // C sets size_mismatch only when the sizes differ; Clang's zeroed stack makes it false
    // otherwise. C compares the int count as unsigned.
    let size_mismatch = states.len() as c_uint > ffi::freq_table_size(id);
    for (index, ps) in states.iter().enumerate() {
        let cost = if size_mismatch {
            ps.cost() as c_uint
        } else {
            ffi::freq_table(id, index)
        };
        cpu.set_freq_to_cost(index, cost);
    }
}

/// C `create_freq_to_cost()`: fills the cost table of each cluster of this CPU's root domain,
/// from WALT's topology setup.
///
/// C reads the root domain before it takes the RCU read lock; here it is read under the lock,
/// which the read side requires.
pub(crate) fn create_freq_to_cost() {
    let rcu = rcu::read_lock();
    let rd = RootDomain::of(ffi::this_cpu(), lb::rcu_read_side(&rcu));
    let mut pd = rd.pd(&rcu);
    while let Some(domain) = pd {
        // A domain without an energy model: C dereferences NULL.
        if let Some(em) = domain.em() {
            create_freq_to_cost_pd(em, &rcu);
        }
        pd = domain.next();
    }
}

/// C `get_util_to_cost(cpu, util)`: the cost of the cluster's lowest performance state that
/// serves `util` with a quarter of headroom, inflated on the biggest cluster above the inflation
/// threshold.
fn util_to_cost(cpu: Cpu, util: usize, rcu: &rcu::Guard) -> usize {
    if boost::disabled() {
        return 0;
    }
    let Some(pd) = Pd::of(cpu.possible()) else {
        return 0;
    };
    let states = pd.states(rcu);
    let freq = mult_frac(cpu.max_possible_freq() as usize, util, 1024);
    let freq = freq.wrapping_add(freq >> 2);

    // C leaves cost unset for a domain without states; Clang's zeroed stack makes it 0.
    let mut cost: usize = 0;
    for (index, ps) in states.iter().enumerate() {
        cost = cpu.freq_to_cost(index) as usize;
        if ps.frequency() >= freq {
            break;
        }
    }

    if ffi::cluster_mask(0, lb::clusters().wrapping_sub(1)).test(cpu.raw())
        && util > ffi::em_inflate_thres() as usize
    {
        mult_frac(cost, ffi::em_inflate_pct() as usize, 100)
    } else {
        cost
    }
}

/// C `walt_cpu_energy(cpu, max_util, sum_util)`: the energy of `sum_util` at the cost that
/// `max_util` asks of the CPU's cluster; 0 for a CPU that is not possible, where C reads past
/// the per-CPU data.
///
/// The pipeline's interrupt work calls it with interrupts off; C relies on that for the energy
/// model's table, and the RCU read lock is taken here.
pub(crate) fn cpu_energy(cpu: c_int, max_util: usize, sum_util: usize) -> usize {
    if sum_util == 0 {
        return 0;
    }
    let Some(cpu) = possible(cpu) else {
        return 0;
    };
    let rcu = rcu::read_lock();
    util_to_cost(cpu, max_util, &rcu).wrapping_mul(sum_util)
}

/// C `walt_em_cpu_energy(pd, max_util, sum_util, output, x)` of the domain whose first CPU is
/// `first`: the energy of `sum_util` at the cost of the frequency that `max_util`, or the
/// current frequency, asks.
fn em_cpu_energy(
    first: c_int,
    max_util: usize,
    sum_util: usize,
    output: Option<&mut EnergyOutput>,
    x: usize,
    rcu: &rcu::Guard,
) -> usize {
    if sum_util == 0 {
        return 0;
    }
    // An empty span: C reads past the per-CPU data.
    let Some(cpu) = possible(first) else {
        return 0;
    };
    let scale_cpu = cpu.scale_cpu();

    // Map the utilization of the busiest CPU of the domain to a frequency, as schedutil does.
    let mut max_util =
        max_util.max(cpu.freq_scale().wrapping_mul(scale_cpu) >> ffi::CAPACITY_SHIFT);
    if max_util >= 1024 {
        max_util = 1023;
    }

    let cost = util_to_cost(cpu, max_util, rcu);

    // The index is checked, as C's bounds check of the output's arrays.
    if let Some(output) = output {
        output.cost[x] = cost as c_ulong;
        output.max_util[x] = max_util as c_ulong;
        output.sum_util[x] = sum_util as c_ulong;
    }
    cost.wrapping_mul(sum_util)
}

/// C `cpu_util_next_walt(cpu, p, dst_cpu)`: the CPU's utilization with the task on `dst_cpu`.
#[inline(always)]
fn cpu_util_next_walt(cpu: Cpu, task: &Task, dst_cpu: c_int) -> usize {
    let mut util = cpu.util();
    let queued = ffi::runnable(task);

    // A queued task counts on its CPU: take it off when it moves, add it to the CPU it moves to.
    // A waking task counts nowhere: add it to the destination.
    if queued {
        if task.cpu() == cpu.raw() as u32 {
            if dst_cpu != cpu.raw() {
                // C: max_t(long, util - task_util(p), 0).
                util = (util.wrapping_sub(task_util(task)) as isize).max(0) as usize;
            }
        } else if dst_cpu == cpu.raw() {
            util = util.wrapping_add(task_util(task));
        }
    } else if dst_cpu == cpu.raw() {
        util = util.wrapping_add(task_util(task));
    }

    util.min(cpu.capacity_orig())
}

/// C `cpu_util_next_walt_prs(cpu, p, dst_cpu, prev_dst_same_cluster, prs)`: the CPU's busy time
/// of the previous window with the task on `dst_cpu`.
#[inline(always)]
fn cpu_util_next_walt_prs(
    cpu: Cpu,
    task: &Task,
    dst_cpu: c_int,
    prev_dst_same_cluster: bool,
    prs: &Prs,
) -> u64 {
    let wts = Wts::of(task);
    // A checked index: C indexes the search's array of WALT_NR_CPUS entries through a pointer,
    // and reads the stack past it for a CPU beyond.
    let mut util = prs[cpu.raw() as usize] as i64;

    if wts.prev_window() != 0 {
        if !prev_dst_same_cluster {
            // An inter-cluster migration of a task outside a related thread group: mimic the
            // fixups.
            util = util.wrapping_sub(i64::from(wts.prev_window_cpu(cpu.raw() as usize)));
            if util < 0 {
                util = 0;
            }
            if cpu.raw() == dst_cpu {
                util = util.wrapping_add(i64::from(wts.prev_window()));
            }
        }
    } else if cpu.raw() == dst_cpu {
        util = util.wrapping_add(i64::from(wts.demand()));
    }

    util as u64
}

/// C `walt_pd_compute_energy(p, dst_cpu, pd, prs, output, x)`: the energy that the domain would
/// spend with the task on `dst_cpu`.
fn pd_compute_energy(
    task: &Task,
    dst_cpu: c_int,
    pd: &Pd,
    prs: &Prs,
    mut output: Option<&mut EnergyOutput>,
    x: usize,
    rcu: &rcu::Guard,
) -> usize {
    let span = Mask::of(pd.span());
    let mut max_util: u64 = 0;
    let mut sum_util: usize = 0;
    // A destination that is not possible: C reads past the per-CPU data.
    let prev_dst_same_cluster =
        possible(dst_cpu).is_some_and(|dst| Cpu::of_task(task).same_cluster(dst));

    // The frequency of the domain follows its CPUs outside the root domain too: count the
    // online ones. A domain wholly outside the root domain is not on its list.
    for cpu in span.and(&ffi::online()).cpus() {
        let Some(cpu) = possible(cpu) else {
            continue;
        };
        sum_util = sum_util.wrapping_add(cpu_util_next_walt(cpu, task, dst_cpu));
        let cpu_util = cpu_util_next_walt_prs(cpu, task, dst_cpu, prev_dst_same_cluster, prs);
        max_util = max_util.max(cpu_util);
    }

    // C scale_time_to_util(): do_div(), which gives 0 for a zero divisor on arm64.
    let max_util = avg::div(max_util, u64::from(ffi::scale_divisor()));

    let first = span.first();
    // The index is checked, as C's bounds check of the output's arrays.
    if let Some(output) = output.as_deref_mut() {
        output.cluster_first_cpu[x] = first as c_uint;
    }

    em_cpu_energy(first, max_util as usize, sum_util, output, x, rcu)
}

/// C `walt_compute_energy(p, dst_cpu, pd, candidates, prs, output)`: the energy that the
/// domains of the candidates and of the task's CPU would spend with the task on `dst_cpu`.
/// `output` gets each domain's detail for the trace event.
pub(crate) fn compute_energy(
    task: &Task,
    dst_cpu: c_int,
    pd: PerfDomain<'_>,
    candidates: &Mask,
    prs: &Prs,
    mut output: Option<&mut EnergyOutput>,
    rcu: &rcu::Guard,
) -> usize {
    let mut energy: usize = 0;
    let mut x: usize = 0;
    let mut next = Some(pd);

    while let Some(domain) = next {
        next = domain.next();
        // A domain without an energy model: C dereferences NULL.
        let Some(em) = domain.em() else {
            continue;
        };
        let span = Mask::of(em.span());
        if candidates.intersects(&span) || span.test(task.cpu() as c_int) {
            let domain_energy =
                pd_compute_energy(task, dst_cpu, em, prs, output.as_deref_mut(), x, rcu);
            energy = energy.wrapping_add(domain_energy);
            x = x.wrapping_add(1);
        }
    }

    energy
}

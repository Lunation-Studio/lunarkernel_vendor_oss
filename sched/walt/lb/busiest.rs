// SPDX-License-Identifier: GPL-2.0-only

//! The busiest CPU of a group for the load balancer and for newidle balance, the newidle search
//! over the clusters, and the choice of the nohz idle balancer.

use lunar::{
    cpu::PossibleCpu,
    cpumask::{
        CpuId,
        Cpumask,
        StackCpumask, //
    },
    ffi::c_int,
    sched::Rq, //
};

use super::higher_capacity;
use crate::ffi::{
    avg,
    lb::{
        self as ffi,
        Cpu,
        ReadSide, //
    }, //
};

/// C `SMALL_TASK_THRESHOLD`.
const SMALL_TASK_THRESHOLD: usize = 102;

/// The load of the CPUs that a search walked, in C's unsigned long arithmetic.
#[derive(Default)]
struct Totals {
    capacity: usize,
    util: usize,
    nr: usize,
    cpus: c_int,
}

impl Totals {
    fn add(&mut self, cpu: Cpu, util: usize) {
        self.cpus = self.cpus.wrapping_add(1);
        self.util = self.util.wrapping_add(util);
        self.capacity = self.capacity.wrapping_add(cpu.capacity_orig());
        self.nr = self.nr.wrapping_add(cpu.rq().cfs_nr_running() as usize);
    }

    /// Whether the group is not loaded enough to give a task to another cluster.
    fn light(&self) -> bool {
        self.nr <= self.cpus as usize
            || self.util.wrapping_mul(1280) < self.capacity.wrapping_mul(1024)
    }
}

/// The CPUs of a mask, in order.
fn cpus(mask: &Cpumask) -> impl Iterator<Item = Cpu> + '_ {
    mask.iter().filter_map(Cpu::of)
}

/// C `find_first_idle_if_others_are_busy()`: an idle CPU of the middle clusters, unless one of
/// them is about to balance as newly idle.
fn find_first_idle_if_others_are_busy() -> Option<Cpu> {
    let mut first_idle = None;
    let mut src_mask = StackCpumask::new_zero();
    let clusters = ffi::clusters();
    for i in 1..clusters - 1 {
        src_mask.or_with(ffi::cpu_array(0, i as usize));
    }
    for cpu in cpus(&src_mask) {
        if !cpu.active() || cpu.halted() {
            continue;
        }
        if cpu.idle() {
            first_idle = Some(cpu);
        }
        if cpu.cpu_util() < SMALL_TASK_THRESHOLD && cpu.rq().nr_running() == 1 {
            // A CPU of the mask is almost idle. When it becomes idle, it balances as newly
            // idle, starting with its own cluster: a kick here would be wasted.
            first_idle = None;
            break;
        }
    }
    first_idle
}

/// C `similar_cap_skip_cpu()`.
fn similar_cap_skip_cpu(cpu: Cpu) -> bool {
    let rq = cpu.rq();
    let cfs_nr_running = rq.cfs_nr_running();
    if cpu.halted() && cfs_nr_running != 0 {
        return false;
    }
    if rq.nr_running() < 2 {
        return true;
    }
    cfs_nr_running == 0
}

/// C `walt_lb_find_busiest_similar_cap_cpu()`.
fn similar_cap(src_mask: &Cpumask) -> Option<Cpu> {
    let mut busiest = None;
    let mut busiest_util = 0;
    for cpu in cpus(src_mask) {
        cpu.trace_util();
        if similar_cap_skip_cpu(cpu) {
            continue;
        }
        let util = cpu.util();
        if util < busiest_util {
            continue;
        }
        busiest_util = util;
        busiest = Some(cpu);
    }
    busiest
}

/// C `walt_lb_find_busiest_from_higher_cap_cpu()`.
fn from_higher_cap(dst: Cpu, src_mask: &Cpumask, rcu: ReadSide<'_>) -> Option<Cpu> {
    let mut busiest = None;
    let mut busiest_util = 0;
    let mut totals = Totals::default();
    let asymcap_boost = dst.asymcap_boost();
    if dst.partly_halted() {
        return None;
    }
    for cpu in cpus(src_mask) {
        if !cpu.active() {
            continue;
        }
        cpu.trace_util();
        let util = cpu.util();
        totals.add(cpu, util);
        let cfs_nr_running = cpu.rq().cfs_nr_running();
        if cfs_nr_running < 2 {
            continue;
        }
        if cfs_nr_running == 2
            && cpu
                .curr(rcu)
                .is_some_and(|curr| ffi::util(curr) < SMALL_TASK_THRESHOLD)
        {
            continue;
        }
        // During rotation, two silver fmax tasks get placed on gold or prime, and the CPU may
        // not be overutilized, but rotation has to spread them out.
        if !ffi::rotation_enabled() && !cpu.overutilized() && !asymcap_boost {
            continue;
        }
        if util < busiest_util {
            continue;
        }
        busiest_util = util;
        busiest = Some(cpu);
    }
    // Don't migrate to a lower cluster unless this high capacity cluster is loaded enough.
    if !ffi::rotation_enabled() && !asymcap_boost && totals.light() {
        busiest = None;
    }
    busiest
}

/// C `walt_lb_find_busiest_from_lower_cap_cpu()`: a higher capacity CPU looks at a lower
/// capacity cluster, where active balance and big tasks are in play.
fn from_lower_cap(
    dst: Cpu,
    src_mask: &Cpumask,
    has_misfit: &mut bool,
    is_newidle: bool,
) -> Option<Cpu> {
    let mut busiest = None;
    let mut busiest_util = 0;
    let mut totals = Totals::default();
    let mut busy_nr_big_tasks = 0;
    let treat_dst_idle = is_newidle || dst.idle();
    for cpu in cpus(src_mask) {
        if !cpu.active() {
            continue;
        }
        cpu.trace_util();
        let util = cpu.util();
        totals.add(cpu, util);
        // No point in selecting this CPU as busy while active balance is in progress.
        if cpu.active_balance() {
            continue;
        }
        // Active migration is allowed only to an idle CPU.
        if cpu.rq().cfs_nr_running() < 2 && (cpu.nr_big_tasks() == 0 || !treat_dst_idle) {
            continue;
        }
        if !ffi::rotation_enabled() && !cpu.overutilized() && !cpu.asymcap_boost() {
            continue;
        }
        if util < busiest_util {
            continue;
        }
        busiest_util = util;
        busiest = Some(cpu);
        busy_nr_big_tasks = cpu.nr_big_tasks();
    }
    if !ffi::rotation_enabled()
        && busy_nr_big_tasks == 0
        && !busiest.is_some_and(Cpu::asymcap_boost)
        && totals.light()
    {
        busiest = None;
    }
    if busy_nr_big_tasks != 0 && busiest.is_some() {
        *has_misfit = true;
    }
    busiest
}

/// C `walt_lb_find_busiest_cpu()`. An empty mask has no busiest CPU, which every search of C
/// returns too (C indexes WALT's runqueue with `nr_cpu_ids` to choose one).
fn find_busiest_cpu(
    dst: Cpu,
    src_mask: &Cpumask,
    has_misfit: &mut bool,
    is_newidle: bool,
    rcu: ReadSide<'_>,
) -> Option<Cpu> {
    let fsrc = src_mask.first().and_then(Cpu::of)?;
    if higher_capacity(dst, fsrc) {
        from_lower_cap(dst, src_mask, has_misfit, is_newidle)
    } else if higher_capacity(fsrc, dst) {
        from_higher_cap(dst, src_mask, rcu)
    } else {
        similar_cap(src_mask)
    }
}

/// The cluster search of `walt_newidle_balance()` with the runqueue unlocked: the busiest CPU
/// in `busy`; returns whether this CPU should pull from it.
pub(super) fn search(
    this: Cpu,
    enough_idle: bool,
    has_misfit: &mut bool,
    busy: &mut Option<Cpu>,
    rcu: ReadSide<'_>,
) -> bool {
    let clusters = ffi::clusters();
    let order = this.cluster_id() as usize;
    for i in 0..clusters {
        let mask = ffi::cpu_array(order, i as usize);
        let src_cluster_id = mask.first().and_then(Cpu::of).map(Cpu::cluster_id);
        *busy = find_busiest_cpu(this, mask, has_misfit, true, rcu);
        let Some(busy_cpu) = *busy else {
            continue;
        };
        // When not idle enough, a small CPU does not help a big one, a big CPU helps a small
        // one only for a misfit task, and CPUs of the same capacity help each other.
        if !enough_idle
            && (this.capacity_orig() < busy_cpu.capacity_orig()
                || (this.capacity_orig() > busy_cpu.capacity_orig() && !*has_misfit))
        {
            continue;
        }
        // When helping the farthest cluster, kick a middle one.
        let this_cluster = this.cluster_id();
        let farthest = clusters > 2
            && ((this_cluster == 0 && src_cluster_id == Some(clusters - 1))
                || (this_cluster == clusters - 1 && src_cluster_id == Some(0)));
        if !farthest {
            return true;
        }
        if let Some(first_idle) = find_first_idle_if_others_are_busy() {
            first_idle.kick();
        } else if ffi::rotation_enabled() && this.capacity_orig() > busy_cpu.capacity_orig() {
            // With big task rotation active, help the smallest at once.
            return true;
        }
    }
    false
}

/// C `walt_find_busiest_queue()`: picks the busiest runqueue of a group (its CPUs `span`) for
/// the load balance of `dst_cpu`.
pub(crate) fn find_busiest_queue(
    dst_cpu: c_int,
    span: &Cpumask,
    env_cpus: &Cpumask,
    busiest: &mut Option<&'static Rq>,
    done: &mut c_int,
    rcu: ReadSide<'_>,
) {
    let fsrc = span.first().and_then(Cpu::of);
    let mut has_misfit = false;
    if avg::disabled() || avg::quiet() {
        return;
    }
    *done = 1;
    *busiest = None;
    // C uses the destination and the first CPU of the group as indexes.
    let (Some(dst), Some(fsrc)) = (Cpu::from_raw(dst_cpu), fsrc) else {
        return;
    };
    // A destination with high interrupt load searches no busy CPU.
    if dst.high_irqload() {
        return;
    }
    let (busiest_cpu, src_word) = if dst.same_cluster(fsrc) {
        // Only one CPU of the same cluster is in the busy group: select it. C traces its
        // uninitialized src_mask on this path; this traces 0.
        (Some(fsrc), 0)
    } else {
        // Inter-cluster migration only when the source group is loaded enough, with the
        // policies of newly idle balance.
        let mut src_mask = StackCpumask::new_zero();
        src_mask.and(span, env_cpus);
        let busiest_cpu = find_busiest_cpu(dst, &src_mask, &mut has_misfit, false, rcu);
        (busiest_cpu, ffi::first_word(&src_mask))
    };
    if let Some(cpu) = busiest_cpu {
        *busiest = Some(cpu.rq());
    }
    ffi::trace_find_busiest_queue(dst_cpu, busiest_cpu.map_or(-1, Cpu::raw), src_word);
}

/// The first idle online CPU of `cpus` other than this one.
fn first_idle(cpus: impl Iterator<Item = Cpu>, this: CpuId) -> Option<Cpu> {
    for cpu in cpus {
        if cpu.id() == this {
            continue;
        }
        if cpu.idle() && cpu.online() {
            return Some(cpu);
        }
    }
    None
}

/// C `walt_find_new_ilb()`: `None` leaves the kernel's choice, `Some(None)` chooses no CPU.
pub(crate) fn new_ilb(nohz_idle: &Cpumask) -> Option<Option<PossibleCpu>> {
    if avg::disabled() {
        return None;
    }
    if avg::quiet() {
        return Some(None);
    }
    let this = CpuId::current();
    let last = ffi::clusters().wrapping_sub(1);
    for i in 0..last {
        let cluster = cpus(ffi::cpu_array(0, i as usize)).filter(|cpu| nohz_idle.test(cpu.id()));
        if let Some(cpu) = first_idle(cluster, this) {
            return Some(Some(cpu.possible()));
        }
    }
    let mut busy = false;
    for i in 0..last {
        let mut util: usize = 0;
        let mut capacity: usize = 0;
        let mut halted = false;
        for cpu in cpus(ffi::cpu_array(0, i as usize)) {
            // As C, sum only up to the first halted CPU, that one included.
            if !halted {
                halted = cpu.halted() || cpu.partly_halted();
                util = util.wrapping_add(cpu.util());
                capacity = capacity.wrapping_add(cpu.capacity_orig());
            }
            if cpu.id() == this {
                continue;
            }
            if cpu.idle() && cpu.online() {
                return Some(Some(cpu.possible()));
            }
        }
        if !halted && util.wrapping_mul(100) > capacity.wrapping_mul(80) {
            busy = true;
        }
    }
    if !busy {
        return Some(None);
    }
    let largest = ffi::cpu_array(0, last as usize);
    let idle = cpus(largest).filter(|cpu| nohz_idle.test(cpu.id()));
    if let Some(cpu) = first_idle(idle, this) {
        return Some(Some(cpu.possible()));
    }
    let busy = cpus(largest).filter(|cpu| !nohz_idle.test(cpu.id()));
    Some(first_idle(busy, this).map(Cpu::possible))
}

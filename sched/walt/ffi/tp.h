/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_TP_H
#define LUNAR_SCHED_WALT_TP_H

#include <linux/types.h>
#include <lunar/rust/helper.h>

#include "../trace.h"
#include "../perf_trace_counters.h"

enum walt_tp_abi {
	WALT_TP_SPAN_SIZE = SPAN_SIZE,
	WALT_TP_L1_CTRS = NUM_L1_CTRS,
};

/* The cycle counter's bit in PMCNTENSET/CLR (CC). */
#define WALT_TP_CYCLE_COUNTER CC

int tracectr_cpu_hotplug_coming_up_rust(unsigned int cpu);
int tracectr_cpu_hotplug_coming_up(unsigned int cpu);

void rust_do_trace_sched_switch_with_ctrs(bool preempt,
					  struct task_struct *prev,
					  struct task_struct *next);
void rust_do_trace_sched_switch_ctrs_cfg(int cpu);
void rust_do_trace_sched_overutilized(int overutilized, char *span);

#ifndef __BINDGEN__
#include <linux/cpu.h>
#include <linux/cpuhotplug.h>
#include <linux/cpumask.h>
#include <linux/minmax.h>
#include <linux/mm.h>
#include <linux/sprintf.h>
#include <asm/barrier.h>
#include <asm/sysreg.h>

LUNAR_RUST_HELPER bool walt_tp_ctrs_enabled(void)
{
	return trace_sched_switch_with_ctrs_enabled();
}

LUNAR_RUST_HELPER bool walt_tp_overutilized_enabled(void)
{
	return trace_sched_overutilized_enabled();
}

LUNAR_RUST_HELPER u32 walt_tp_read_cntenset(void)
{
	return read_sysreg(pmcntenset_el0);
}

LUNAR_RUST_HELPER void walt_tp_write_cntenclr(u32 val)
{
	write_sysreg(val, pmcntenclr_el0);
}

LUNAR_RUST_HELPER void walt_tp_write_cntenset(u32 val)
{
	write_sysreg(val, pmcntenset_el0);
}

LUNAR_RUST_HELPER void walt_tp_save_cntenset(u32 cpu, u32 val)
{
	per_cpu(cntenset_val, cpu) = val;
}

LUNAR_RUST_HELPER void walt_tp_save_ccnt(u32 cpu)
{
	per_cpu(previous_ccnt, cpu) = read_sysreg(pmccntr_el0);
}

/* Selects event counter @i, then reads it. */
LUNAR_RUST_HELPER void walt_tp_save_l1(u32 cpu, u32 i)
{
	write_sysreg(i, pmselr_el0);
	isb();
	per_cpu(previous_l1_cnts[i], cpu) = read_sysreg(pmxevcntr_el0);
}

/*
 * cpumap_print_to_pagebuf(false, buf, span), bounded also by the SPAN_SIZE
 * buffer: the same text where it fits, cut short where C wrote past the
 * buffer (more than 4 * (SPAN_SIZE - 2) CPUs).
 */
LUNAR_RUST_HELPER void walt_tp_print_span(char *buf, const struct cpumask *span)
{
	size_t len = min_t(size_t, SPAN_SIZE, PAGE_SIZE - offset_in_page(buf));

	scnprintf(buf, len, "%*pb\n", cpumask_pr_args(span));
}

LUNAR_RUST_HELPER int walt_tp_cpuhp_setup(void)
{
	return cpuhp_setup_state_nocalls(CPUHP_AP_ONLINE_DYN,
					 "tracectr_cpu_hotplug",
					 tracectr_cpu_hotplug_coming_up, NULL);
}

/* As the C code did: the base dynamic state, not the one setup returned. */
LUNAR_RUST_HELPER void walt_tp_cpuhp_remove(void)
{
	cpuhp_remove_state_nocalls(CPUHP_AP_ONLINE_DYN);
}
#endif

#endif

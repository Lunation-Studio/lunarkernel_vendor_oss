/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_CYCLES_H
#define LUNAR_SCHED_WALT_CYCLES_H

#include <linux/cpufreq.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

enum walt_cpufreq_abi {
	WALT_POLICY_CPU = offsetof(struct cpufreq_policy, cpu),
	WALT_POLICY_CUR = offsetof(struct cpufreq_policy, cur),
	WALT_POLICY_RELATED = offsetof(struct cpufreq_policy, related_cpus),
	WALT_POLICY_GOVERNOR = offsetof(struct cpufreq_policy, governor),
	WALT_POLICY_CONSTRAINTS = offsetof(struct cpufreq_policy, constraints),
	WALT_GOVERNOR_NAME = offsetof(struct cpufreq_governor, name),
};

typedef void (*walt_transition_probe_t)(void *, struct cpufreq_policy *);
DECLARE_PER_CPU(rwlock_t, walt_cycle_lock);

u64 walt_cpu_cycle_counter(int cpu, u64 wc);
void walt_cpufreq_transition_rust(void *unused, struct cpufreq_policy *policy);
void walt_cpufreq_transition(void *unused, struct cpufreq_policy *policy);

#ifndef __BINDGEN__
/* trace.h leaves TRACE_INCLUDE_PATH defined; this hook header redefines it. */
#undef TRACE_INCLUDE_PATH
#include <trace/hooks/cpufreq.h>

LUNAR_RUST_HELPER int walt_register_transition(walt_transition_probe_t probe)
{
	return register_trace_android_rvh_cpufreq_transition(probe, NULL);
}
#endif

#endif

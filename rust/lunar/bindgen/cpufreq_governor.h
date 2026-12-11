/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_BINDGEN_CPUFREQ_GOVERNOR_H
#define LUNAR_RUST_LUNAR_BINDGEN_CPUFREQ_GOVERNOR_H

#include <linux/cpufreq.h>
#include <linux/irq_work.h>

enum lunar_irq_work_flag {
	LUNAR_IRQ_WORK_HARD = IRQ_WORK_HARD_IRQ,
};

#ifdef CONFIG_CPU_FREQ
enum lunar_cpufreq_policy_field {
	LUNAR_CPUFREQ_CPU = offsetof(struct cpufreq_policy, cpu),
	LUNAR_CPUFREQ_CURRENT = offsetof(struct cpufreq_policy, cur),
	LUNAR_CPUFREQ_MIN = offsetof(struct cpufreq_policy, min),
	LUNAR_CPUFREQ_MAX = offsetof(struct cpufreq_policy, max),
	LUNAR_CPUFREQ_HARDWARE_MAX =
		offsetof(struct cpufreq_policy, cpuinfo.max_freq),
	LUNAR_CPUFREQ_FAST_POSSIBLE =
		offsetof(struct cpufreq_policy, fast_switch_possible),
	LUNAR_CPUFREQ_FAST_ENABLED =
		offsetof(struct cpufreq_policy, fast_switch_enabled),
	LUNAR_CPUFREQ_CPUS = offsetof(struct cpufreq_policy, cpus),
	LUNAR_CPUFREQ_RELATED = offsetof(struct cpufreq_policy, related_cpus),
	LUNAR_CPUFREQ_DATA = offsetof(struct cpufreq_policy, governor_data),
	LUNAR_CPUFREQ_EFFICIENCIES =
		offsetof(struct cpufreq_policy, efficiencies_available),
	LUNAR_CPUFREQ_TABLE = offsetof(struct cpufreq_policy, freq_table),
	LUNAR_CPUFREQ_RESOLVED =
		offsetof(struct cpufreq_policy, cached_resolved_idx),
};

enum lunar_cpufreq_relation {
	LUNAR_CPUFREQ_RELATION_HE = CPUFREQ_RELATION_HE,
	LUNAR_CPUFREQ_RELATION_LE = CPUFREQ_RELATION_LE,
};
#endif

#endif

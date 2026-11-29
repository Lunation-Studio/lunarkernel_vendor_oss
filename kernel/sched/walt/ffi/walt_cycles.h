/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef _WALT_CYCLES_FFI_H
#define _WALT_CYCLES_FFI_H

#include <linux/cpufreq.h>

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
int walt_register_transition(walt_transition_probe_t probe);
void walt_cycle_lock_init(rwlock_t *lock);
unsigned long walt_cycle_read_lock(rwlock_t *lock);
void walt_cycle_read_unlock(rwlock_t *lock, unsigned long flags);
unsigned long walt_cycle_write_lock(rwlock_t *lock);
void walt_cycle_write_unlock(rwlock_t *lock, unsigned long flags);

#ifndef __BINDGEN__
#include <trace/hooks/cpufreq.h>

static inline unsigned long walt_c_cycle_read_lock(rwlock_t *lock)
{
	unsigned long flags;

	read_lock_irqsave(lock, flags);
	return flags;
}

static inline unsigned long walt_c_cycle_write_lock(rwlock_t *lock)
{
	unsigned long flags;

	write_lock_irqsave(lock, flags);
	return flags;
}
#endif

#endif

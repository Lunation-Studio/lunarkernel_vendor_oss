/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_INPUT_BOOST_H
#define LUNAR_SCHED_WALT_INPUT_BOOST_H

#include <linux/cpufreq.h>
#include <linux/pm_qos.h>
#include <linux/workqueue.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

void do_input_boost(struct work_struct *work);
void do_input_boost_rust(struct work_struct *work);
void do_input_boost_rem(struct work_struct *work);
void do_input_boost_rem_rust(struct work_struct *work);

#ifndef __BINDGEN__
#include "../walt_lunar_boost.h"

/* Only the helpers below print with the input-boost prefix. */
#pragma push_macro("pr_fmt")
#undef pr_fmt
#define pr_fmt(fmt) "input-boost: " fmt

LUNAR_RUST_HELPER void walt_input_boost_init_work(struct work_struct *boost,
						  struct delayed_work *rem)
{
	INIT_WORK(boost, do_input_boost);
	INIT_DELAYED_WORK(rem, do_input_boost_rem);
}

LUNAR_RUST_HELPER bool walt_input_boost_queue(struct workqueue_struct *wq,
					      struct work_struct *work)
{
	return queue_work(wq, work);
}

LUNAR_RUST_HELPER bool walt_input_boost_queue_rem(struct workqueue_struct *wq,
						  struct delayed_work *rem,
						  unsigned int ms)
{
	return queue_delayed_work(wq, rem, msecs_to_jiffies(ms));
}

LUNAR_RUST_HELPER bool walt_input_boost_pending(struct work_struct *work)
{
	return work_pending(work);
}

LUNAR_RUST_HELPER void walt_input_boost_copy_online(struct cpumask *mask)
{
	*mask = *cpu_online_mask;
}

/* The next CPU of for_each_cpu() from cpu on, or -1 past the last one. */
LUNAR_RUST_HELPER int walt_input_boost_next_cpu(unsigned int cpu,
						const struct cpumask *mask)
{
	cpu = find_next_bit(cpumask_bits(mask), small_cpumask_bits, cpu);
	return cpu < small_cpumask_bits ? cpu : -1;
}

LUNAR_RUST_HELPER void
walt_input_boost_drop_related(struct cpumask *mask,
			      struct cpufreq_policy *policy)
{
	cpumask_andnot(mask, mask, policy->related_cpus);
}

LUNAR_RUST_HELPER unsigned int
walt_input_boost_policy_cpu(struct cpufreq_policy *policy)
{
	return policy->cpu;
}

LUNAR_RUST_HELPER int
walt_input_boost_add_request(struct cpufreq_policy *policy,
			     struct freq_qos_request *req)
{
	return freq_qos_add_request(&policy->constraints, req, FREQ_QOS_MIN,
				    policy->min);
}

LUNAR_RUST_HELPER void
walt_input_boost_debug_before(struct cpufreq_policy *policy,
			      unsigned int ib_min)
{
	pr_debug("CPU%u policy min before boost: %u kHz\n", policy->cpu,
		 policy->min);
	pr_debug("CPU%u boost min: %u kHz\n", policy->cpu, ib_min);
}

LUNAR_RUST_HELPER void
walt_input_boost_debug_after(struct cpufreq_policy *policy)
{
	pr_debug("CPU%u policy min after boost: %u kHz\n", policy->cpu,
		 policy->min);
}

LUNAR_RUST_HELPER void walt_input_boost_debug_reset(void)
{
	pr_debug("Resetting input boost min for all CPUs\n");
}

LUNAR_RUST_HELPER void walt_input_boost_debug_set(void)
{
	pr_debug("Setting input boost min for all CPUs\n");
}

LUNAR_RUST_HELPER void walt_input_boost_update_error(unsigned int ib_min)
{
	pr_err("Failed to update freq constraint in boost_adjust: %d\n",
	       ib_min);
}

/* func is the name of the C function that printed this message. */
LUNAR_RUST_HELPER void walt_input_boost_policy_error(const char *func, int cpu)
{
	pr_err("%s: cpufreq policy not found for cpu%d\n", func, cpu);
}

LUNAR_RUST_HELPER void walt_input_boost_add_error(int ret)
{
	pr_err("%s: Failed to add freq constraint (%d)\n", "input_boost_init",
	       ret);
}

LUNAR_RUST_HELPER void walt_input_boost_boost_error(bool enable)
{
	if (enable)
		pr_err("input-boost: sched boost enable failed\n");
	else
		pr_err("input-boost: sched boost disable failed\n");
}

#pragma pop_macro("pr_fmt")

LUNAR_RUST_HELPER void walt_input_boost_report(unsigned int floor)
{
	walt_lunar_boost_input(floor);
}

/* The OEM hooks exist only with CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS; Rust calls these only then. */
LUNAR_RUST_HELPER unsigned int walt_input_boost_oem_freq(int cpu)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_input_boost_freq(cpu);
	return 0;
}

LUNAR_RUST_HELPER void walt_input_boost_oem_params(unsigned int *boost,
						   unsigned int *ms)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_input_boost_params(boost, ms);
}

LUNAR_RUST_HELPER bool walt_input_boost_oem_select(unsigned int type,
						   unsigned int code)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		return walt_oem_input_boost_select(type, code);
	return false;
}

LUNAR_RUST_HELPER void walt_input_boost_oem_reset(void)
{
	if (IS_ENABLED(CONFIG_LUNAR_SCHED_WALT_OEM_HOOKS))
		walt_oem_input_boost_reset();
}
#endif

#endif

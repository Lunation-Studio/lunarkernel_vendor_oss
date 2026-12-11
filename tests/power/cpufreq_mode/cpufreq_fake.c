// SPDX-License-Identifier: GPL-2.0-only
/*
 * Fake CPUFreq driver for the QEMU test of power/cpufreq_mode.
 *
 * Two policies: the first half of the possible CPUs (little) and the second
 * half (big), or one policy with every CPU when there is only one CPU. The
 * tables differ so that the cap of each policy is checked on its own: the
 * little table is ascending, the big one descending and nonuniform. A
 * frequency change only records the new frequency, which get() returns, so
 * scaling_cur_freq and the cpu_frequency trace event follow the governor.
 * Loading the module creates the policies and unloading it removes them.
 */

#include <linux/cpufreq.h>
#include <linux/cpumask.h>
#include <linux/module.h>
#include <linux/version.h>

static struct cpufreq_frequency_table cft_little[] = {
	{ .frequency = 300000 },  { .frequency = 576000 },
	{ .frequency = 1017600 }, { .frequency = 1497600 },
	{ .frequency = 1804800 }, { .frequency = CPUFREQ_TABLE_END },
};

static struct cpufreq_frequency_table cft_big[] = {
	{ .frequency = 3000000 },	    { .frequency = 2200000 },
	{ .frequency = 1200000 },	    { .frequency = 600000 },
	{ .frequency = CPUFREQ_TABLE_END },
};

/* The frequency of each policy, indexed by cft_is_big(); starts at the maximum. */
static unsigned int cft_cur[2] = { 1804800, 3000000 };

static bool cft_is_big(unsigned int cpu)
{
	unsigned int half = nr_cpu_ids / 2;

	return half && cpu >= half;
}

static int cft_init(struct cpufreq_policy *policy)
{
	bool big = cft_is_big(policy->cpu);
	unsigned int cpu;

	policy->freq_table = big ? cft_big : cft_little;
	policy->cpuinfo.transition_latency = 0;
	cpumask_clear(policy->cpus);
	for_each_possible_cpu(cpu)
		if (cft_is_big(cpu) == big)
			cpumask_set_cpu(cpu, policy->cpus);
	policy->cur = READ_ONCE(cft_cur[big]);
	return 0;
}

static int cft_target_index(struct cpufreq_policy *policy, unsigned int index)
{
	WRITE_ONCE(cft_cur[cft_is_big(policy->cpu)],
		   policy->freq_table[index].frequency);
	return 0;
}

static unsigned int cft_get(unsigned int cpu)
{
	return READ_ONCE(cft_cur[cft_is_big(cpu)]);
}

static struct cpufreq_driver cft_driver = {
	.name = "lunar-cft",
	.init = cft_init,
	.verify = cpufreq_generic_frequency_table_verify,
	.target_index = cft_target_index,
	.get = cft_get,
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
	/* The 6.18 core adds scaling_available_frequencies to every policy with a table. */
	.attr = cpufreq_generic_attr,
#endif
};

static int __init cft_module_init(void)
{
	return cpufreq_register_driver(&cft_driver);
}

static void __exit cft_module_exit(void)
{
	cpufreq_unregister_driver(&cft_driver);
}

module_init(cft_module_init);
module_exit(cft_module_exit);

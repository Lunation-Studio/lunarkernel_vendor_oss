// SPDX-License-Identifier: GPL-2.0-only
/*
 * Copyright (c) 2023-2024, Qualcomm Innovation Center, Inc. All rights reserved.
 */
#include <linux/init.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/of_address.h>
#include <linux/of_platform.h>
#include <linux/platform_device.h>
#include <linux/topology.h>

#include "walt.h"

#define CYCLE_CNTR_OFFSET(core_id, acc_count)		\
				(acc_count ? ((core_id + 1) * 4) : 0)

struct cpufreq_counter {
	u64 total_cycle_counter;
	u32 prev_cycle_counter;
	spinlock_t lock;
};

static struct cpufreq_counter walt_cpufreq_counter[NR_CPUS];

struct walt_cpufreq_soc_data {
	u32 reg_enable;
	u32 reg_cycle_cntr;
	bool accumulative_counter;
};

struct walt_cpufreq_data {
	void __iomem *base;
	const struct walt_cpufreq_soc_data *soc_data;
};

static struct walt_cpufreq_data cpufreq_data[MAX_CLUSTERS];

static u64 walt_cpufreq_get_cpu_cycle_counter(int cpu, u64 wc)
{
	const struct walt_cpufreq_soc_data *soc_data;
	struct cpufreq_counter *cpu_counter;
	struct walt_cpufreq_data *data;
	u64 cycle_counter_ret;
	unsigned long flags;
	u16 offset;
	u32 val;

	data = &cpufreq_data[cpu_cluster(cpu)->id];
	soc_data = data->soc_data;

	cpu_counter = &walt_cpufreq_counter[cpu];
	spin_lock_irqsave(&cpu_counter->lock, flags);

	offset = CYCLE_CNTR_OFFSET(topology_core_id(cpu),
					soc_data->accumulative_counter);
	val = readl_relaxed(data->base +
					soc_data->reg_cycle_cntr + offset);

	if (val < cpu_counter->prev_cycle_counter) {
		/* Handle counter overflow */
		cpu_counter->total_cycle_counter += UINT_MAX -
			cpu_counter->prev_cycle_counter + val;
		cpu_counter->prev_cycle_counter = val;
	} else {
		cpu_counter->total_cycle_counter += val -
			cpu_counter->prev_cycle_counter;
		cpu_counter->prev_cycle_counter = val;
	}
	cycle_counter_ret = cpu_counter->total_cycle_counter;
	spin_unlock_irqrestore(&cpu_counter->lock, flags);

	pr_debug("CPU %u, core-id 0x%x, offset %u cycle_counts=%llu\n",
			cpu, topology_core_id(cpu), offset, cycle_counter_ret);

	return cycle_counter_ret;
}

static int walt_cpufreq_cycle_cntr_driver_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct resource *res;
	struct of_phandle_args args;
	struct device_node *cpu_np;
	void __iomem *base;
	int ret = -ENODEV, index, cpu;
	struct walt_sched_cluster *cluster;

	for_each_sched_cluster(cluster) {
		cpu = cluster_first_cpu(cluster);
		cpu_np = of_cpu_device_node_get(cpu);
		if (!cpu_np)
			return -EINVAL;

		ret = of_parse_phandle_with_args(cpu_np, "qcom,freq-domain",
					 "#freq-domain-cells", 0, &args);
		of_node_put(cpu_np);
		if (ret)
			return ret;

		index = args.args[0];

		res = platform_get_resource(pdev, IORESOURCE_MEM, index);
		if (!res) {
			dev_err(dev, "failed to get mem resource %d\n", index);
			return -ENODEV;
		}

		base = devm_ioremap(dev, res->start, resource_size(res));
		if (!base) {
			dev_err(dev, "failed to map resource %pR\n", res);
			return -ENOMEM;
		}

		cpufreq_data[cluster->id].soc_data = of_device_get_match_data(&pdev->dev);
		cpufreq_data[cluster->id].base = base;

		/* HW should be in enabled state to proceed */
		if (!(readl_relaxed(base + cpufreq_data[cluster->id].soc_data->reg_enable) & 0x1)) {
			dev_err(dev, "Domain-%d cpufreq hardware not enabled\n", index);
			return -ENODEV;
		}
	}

	if (!walt_get_cycle_counts_cb) {
		for_each_possible_cpu(cpu)
			spin_lock_init(&walt_cpufreq_counter[cpu].lock);
		walt_get_cycle_counts_cb = walt_cpufreq_get_cpu_cycle_counter;
		use_cycle_counter = true;
		complete(&walt_get_cycle_counts_cb_completion);

		return 0;
	}

	return ret;
}

static void walt_cpufreq_cycle_cntr_driver_remove(struct platform_device *pdev)
{
}

static const struct walt_cpufreq_soc_data hw_soc_data = {
	.reg_enable = 0x0,
	.reg_cycle_cntr = 0x9c0,
	.accumulative_counter = false,
};

static const struct walt_cpufreq_soc_data epss_soc_data = {
	.reg_enable = 0x0,
	.reg_cycle_cntr = 0x3c4,
	.accumulative_counter = true,
};

static const struct of_device_id walt_cpufreq_cycle_cntr_match[] = {
	{ .compatible = "qcom,cycle-cntr-hw", .data = &hw_soc_data },
	{ .compatible = "qcom,epss", .data = &epss_soc_data },
	{}
};

static struct platform_driver walt_cpufreq_cycle_cntr_driver = {
	.driver = {
		.name = "walt-cpufreq-cycle-cntr",
		.of_match_table = walt_cpufreq_cycle_cntr_match
	},
	.probe = walt_cpufreq_cycle_cntr_driver_probe,
	.remove = walt_cpufreq_cycle_cntr_driver_remove,
};

int walt_cpufreq_cycle_cntr_driver_register(void)
{
	return platform_driver_register(&walt_cpufreq_cycle_cntr_driver);
}

/*
 * Devices whose device tree has no /soc/walt node (for example a stock tree written for an
 * older kernel) still describe the same EPSS or OSM registers in the cpufreq hardware node
 * that each CPU's qcom,freq-domain points to. Map them from there: the counters are only
 * read, and of_iomap() does not claim the regions that qcom-cpufreq-hw already owns.
 */
int walt_cpufreq_cycle_cntr_from_cpufreq_node(void)
{
	void __iomem *base[MAX_CLUSTERS] = { };
	const struct walt_cpufreq_soc_data *soc_data[MAX_CLUSTERS] = { };
	struct walt_sched_cluster *cluster;
	struct of_phandle_args args;
	struct device_node *cpu_np;
	int ret, cpu, id;

	for_each_sched_cluster(cluster) {
		id = cluster->id;
		cpu = cluster_first_cpu(cluster);
		cpu_np = of_cpu_device_node_get(cpu);
		if (!cpu_np) {
			ret = -EINVAL;
			goto unmap;
		}
		ret = of_parse_phandle_with_args(cpu_np, "qcom,freq-domain",
						 "#freq-domain-cells", 0, &args);
		of_node_put(cpu_np);
		if (ret)
			goto unmap;

		if (of_device_is_compatible(args.np, "qcom,cpufreq-epss"))
			soc_data[id] = &epss_soc_data;
		else if (of_device_is_compatible(args.np, "qcom,cpufreq-hw"))
			soc_data[id] = &hw_soc_data;
		if (soc_data[id])
			base[id] = of_iomap(args.np, args.args[0]);
		of_node_put(args.np);
		if (!soc_data[id] || !base[id]) {
			ret = -ENODEV;
			goto unmap;
		}

		/* HW should be in enabled state to proceed */
		if (!(readl_relaxed(base[id] + soc_data[id]->reg_enable) & 0x1)) {
			pr_err("sched_walt: CPU%d cpufreq hardware not enabled\n", cpu);
			ret = -ENODEV;
			goto unmap;
		}
	}

	if (walt_get_cycle_counts_cb) {
		ret = -EBUSY;
		goto unmap;
	}
	for_each_sched_cluster(cluster) {
		cpufreq_data[cluster->id].soc_data = soc_data[cluster->id];
		cpufreq_data[cluster->id].base = base[cluster->id];
	}
	for_each_possible_cpu(cpu)
		spin_lock_init(&walt_cpufreq_counter[cpu].lock);
	walt_get_cycle_counts_cb = walt_cpufreq_get_cpu_cycle_counter;
	use_cycle_counter = true;
	complete(&walt_get_cycle_counts_cb_completion);
	return 0;

unmap:
	for (id = 0; id < MAX_CLUSTERS; id++)
		if (base[id])
			iounmap(base[id]);
	return ret;
}

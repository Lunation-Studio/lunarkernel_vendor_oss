/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef LUNAR_SCHED_WALT_CYCLE_COUNTER_H
#define LUNAR_SCHED_WALT_CYCLE_COUNTER_H

#include <linux/io.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <lunar/rust/helper.h>

#include "../walt.h"

/* The registers of one generation of cpufreq hardware. */
struct walt_cpufreq_soc_data {
	u32 reg_enable;
	u32 reg_cycle_cntr;
	bool accumulative_counter;
};

extern const struct walt_cpufreq_soc_data walt_cpufreq_hw_soc_data;
extern const struct walt_cpufreq_soc_data walt_cpufreq_epss_soc_data;

u64 walt_cpufreq_get_cpu_cycle_counter(int cpu, u64 wc);
u64 walt_get_ncc_gclk_cycle_counter(int cpu, u64 wc);
int walt_cpufreq_cycle_cntr_driver_probe(struct platform_device *pdev);
int walt_cpufreq_cycle_cntr_driver_probe_rust(struct platform_device *pdev);
int walt_gclk_cycle_counter_driver_probe(struct platform_device *pdev);
int walt_gclk_cycle_counter_driver_probe_rust(struct platform_device *pdev);

#ifndef __BINDGEN__
#include <linux/of_address.h>
#include <linux/of_platform.h>
#include <linux/topology.h>

LUNAR_RUST_HELPER void
walt_cycle_counter_driver_remove(struct platform_device *pdev)
{
}

LUNAR_RUST_HELPER int walt_cpufreq_cycle_counter_register(void)
{
	static const struct of_device_id match[] = {
		{ .compatible = "qcom,cycle-cntr-hw",
		  .data = &walt_cpufreq_hw_soc_data },
		{ .compatible = "qcom,epss",
		  .data = &walt_cpufreq_epss_soc_data },
		{}
	};
	static struct platform_driver driver = {
		.driver = { .name = "walt-cpufreq-cycle-cntr",
			    .of_match_table = match },
		.probe = walt_cpufreq_cycle_cntr_driver_probe,
		.remove = walt_cycle_counter_driver_remove,
	};

	return platform_driver_register(&driver);
}

LUNAR_RUST_HELPER int walt_gclk_cycle_counter_register(void)
{
	static const struct of_device_id match[] = {
		{ .compatible = "qcom,gclk" }, {}
	};
	static struct platform_driver driver = {
		.driver = { .name = "walt-gclk-cycle-counter",
			    .of_match_table = match },
		.probe = walt_gclk_cycle_counter_driver_probe,
		.remove = walt_cycle_counter_driver_remove,
	};

	return platform_driver_register(&driver);
}

/* The cluster after cluster on cluster_head, the first for NULL, or NULL past the last. */
LUNAR_RUST_HELPER struct walt_sched_cluster *
walt_cycle_counter_next_cluster(struct walt_sched_cluster *cluster)
{
	struct list_head *pos = cluster ? &cluster->list : &cluster_head;
	struct list_head *next = READ_ONCE(pos->next);

	if (next == &cluster_head)
		return NULL;
	return list_entry(next, struct walt_sched_cluster, list);
}

LUNAR_RUST_HELPER int
walt_cycle_counter_first_cpu(struct walt_sched_cluster *cluster)
{
	return cluster_first_cpu(cluster);
}

LUNAR_RUST_HELPER int walt_cycle_counter_cpu_cluster(int cpu)
{
	return cpu_cluster(cpu)->id;
}

LUNAR_RUST_HELPER int walt_cycle_counter_core_id(int cpu)
{
	return topology_core_id(cpu);
}

LUNAR_RUST_HELPER int walt_cycle_counter_cluster_id(int cpu)
{
	return topology_cluster_id(cpu);
}

/*
 * The node and first cell of the qcom,freq-domain phandle of cpu: -EINVAL without a CPU
 * node, else the error of of_parse_phandle_with_args(). The node keeps its reference.
 */
LUNAR_RUST_HELPER int
walt_cycle_counter_freq_domain(int cpu, struct device_node **np, u32 *index)
{
	struct of_phandle_args args;
	struct device_node *cpu_np;
	int ret;

	cpu_np = of_cpu_device_node_get(cpu);
	if (!cpu_np)
		return -EINVAL;

	ret = of_parse_phandle_with_args(cpu_np, "qcom,freq-domain",
					 "#freq-domain-cells", 0, &args);
	of_node_put(cpu_np);
	if (ret)
		return ret;

	*np = args.np;
	*index = args.args[0];
	return 0;
}

LUNAR_RUST_HELPER bool walt_cycle_counter_compatible(struct device_node *np,
						     const char *compat)
{
	return of_device_is_compatible(np, compat);
}

LUNAR_RUST_HELPER void __iomem *
walt_cycle_counter_of_iomap(struct device_node *np, int index)
{
	return of_iomap(np, index);
}

LUNAR_RUST_HELPER void walt_cycle_counter_node_put(struct device_node *np)
{
	of_node_put(np);
}

LUNAR_RUST_HELPER void walt_cycle_counter_iounmap(void __iomem *base)
{
	iounmap(base);
}

LUNAR_RUST_HELPER struct resource *
walt_cycle_counter_mem(struct platform_device *pdev, unsigned int index)
{
	return platform_get_resource(pdev, IORESOURCE_MEM, index);
}

LUNAR_RUST_HELPER bool walt_cycle_counter_request(struct platform_device *pdev,
						  struct resource *res)
{
	return devm_request_mem_region(&pdev->dev, res->start,
				       resource_size(res), res->name);
}

LUNAR_RUST_HELPER void __iomem *
walt_cycle_counter_ioremap(struct platform_device *pdev, struct resource *res)
{
	return devm_ioremap(&pdev->dev, res->start, resource_size(res));
}

LUNAR_RUST_HELPER const struct walt_cpufreq_soc_data *
walt_cycle_counter_match_data(struct platform_device *pdev)
{
	return of_device_get_match_data(&pdev->dev);
}

LUNAR_RUST_HELPER u32 walt_cycle_counter_readl(const void __iomem *addr)
{
	return readl_relaxed(addr);
}

LUNAR_RUST_HELPER u64 walt_cycle_counter_readq(const void __iomem *addr)
{
	return readq_relaxed(addr);
}

LUNAR_RUST_HELPER void
walt_cycle_counter_mem_error(struct platform_device *pdev, int index)
{
	dev_err(&pdev->dev, "failed to get mem resource %d\n", index);
}

LUNAR_RUST_HELPER void
walt_cycle_counter_request_error(struct platform_device *pdev,
				 struct resource *res)
{
	dev_err(&pdev->dev, "failed to request resource %pR\n", res);
}

LUNAR_RUST_HELPER void
walt_cycle_counter_map_error(struct platform_device *pdev, struct resource *res)
{
	dev_err(&pdev->dev, "failed to map resource %pR\n", res);
}

LUNAR_RUST_HELPER void
walt_cycle_counter_domain_error(struct platform_device *pdev, int index)
{
	dev_err(&pdev->dev, "Domain-%d cpufreq hardware not enabled\n", index);
}

#pragma push_macro("pr_fmt")
#undef pr_fmt
#define pr_fmt(fmt) fmt

LUNAR_RUST_HELPER void walt_cycle_counter_cpu_error(int cpu)
{
	pr_err("sched_walt: CPU%d cpufreq hardware not enabled\n", cpu);
}

#pragma pop_macro("pr_fmt")
#endif

#endif

// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the lunar_platform sample: a software platform device with one
 * interrupt, for the IRQ part of the test.
 *
 * QEMU virt does not wire GIC SPI 100, so nothing else uses it. The device
 * carries the mapped Linux IRQ as its only resource and a driver_override for
 * lunar_platform, so the Rust driver probes it although it has no OF node.
 * lunar_platform_soft_kick() makes the GIC deliver the edge interrupt once by
 * setting its pending state.
 */

#include <linux/err.h>
#include <linux/interrupt.h>
#include <linux/ioport.h>
#include <linux/irq.h>
#include <linux/irqdomain.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/string.h>
#include <linux/version.h>
#include "lunar_platform_soft.h"

#define LUNAR_PLATFORM_SPI 100

struct platform_device *lunar_platform_soft_add(void)
{
	static const char driver[] = "lunar_platform";
	struct irq_fwspec spec = {
		.param_count = 3,
		.param = { 0 /* SPI */, LUNAR_PLATFORM_SPI,
			   IRQ_TYPE_EDGE_RISING },
	};
	struct platform_device *pdev;
	struct device_node *gic;
	struct resource res;
	unsigned int irq;
	int ret;

	gic = of_find_compatible_node(NULL, NULL, "arm,gic-v3");
	if (!gic)
		return ERR_PTR(-ENODEV);
	spec.fwnode = of_fwnode_handle(gic);
	irq = irq_create_fwspec_mapping(&spec);
	of_node_put(gic);
	if (!irq)
		return ERR_PTR(-ENXIO);

	pdev = platform_device_alloc("lunar_platform_irq", PLATFORM_DEVID_NONE);
	if (!pdev) {
		ret = -ENOMEM;
		goto err_mapping;
	}
	res = (struct resource)DEFINE_RES_IRQ(irq);
	ret = platform_device_add_resources(pdev, &res, 1);
	if (ret)
		goto err_put;
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	ret = device_set_driver_override(&pdev->dev, driver);
#else
	ret = driver_set_override(&pdev->dev, &pdev->driver_override, driver,
				  strlen(driver));
#endif
	if (ret)
		goto err_put;
	ret = platform_device_add(pdev);
	if (ret)
		goto err_put;
	return pdev;

err_put:
	platform_device_put(pdev);
err_mapping:
	irq_dispose_mapping(irq);
	return ERR_PTR(ret);
}

void lunar_platform_soft_del(struct platform_device *pdev)
{
	int irq = platform_get_irq(pdev, 0);

	platform_device_unregister(pdev);
	if (irq > 0)
		irq_dispose_mapping(irq);
}

int lunar_platform_soft_kick(unsigned int irq)
{
	return irq_set_irqchip_state(irq, IRQCHIP_STATE_PENDING, true);
}

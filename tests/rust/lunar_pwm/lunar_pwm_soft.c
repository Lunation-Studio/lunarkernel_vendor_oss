// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the lunar_pwm sample: the software platform device
 * "lunar_pwm_dev" with a driver_override for lunar_pwm, so that the Rust
 * driver probes it although it has no OF node.
 */

#include <linux/err.h>
#include <linux/platform_device.h>
#include <linux/string.h>
#include <linux/version.h>
#include "lunar_pwm_soft.h"

void *lunar_pwm_soft_add(void)
{
	static const char driver[] = "lunar_pwm";
	struct platform_device *pdev;
	int ret;

	pdev = platform_device_alloc("lunar_pwm_dev", PLATFORM_DEVID_NONE);
	if (!pdev)
		return ERR_PTR(-ENOMEM);
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	ret = device_set_driver_override(&pdev->dev, driver);
#else
	ret = driver_set_override(&pdev->dev, &pdev->driver_override, driver,
				  strlen(driver));
#endif
	if (!ret)
		ret = platform_device_add(pdev);
	if (ret) {
		platform_device_put(pdev);
		return ERR_PTR(ret);
	}
	return pdev;
}

void lunar_pwm_soft_del(void *pdev)
{
	platform_device_unregister(pdev);
	pr_info("lunar_pwm: device removed\n");
}

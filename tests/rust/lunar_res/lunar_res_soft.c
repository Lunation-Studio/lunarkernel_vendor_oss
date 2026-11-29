// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the lunar_res sample: the resources for the Rust driver.
 *
 * - A fixed-rate clock "lunar_res_clk" (19.2 MHz) with a clkdev lookup for
 *   dev_id "lunar_res_dev" and no con_id, so clk_get(dev, NULL) finds it.
 * - A fixed 1.8 V regulator: a "reg-fixed-voltage" device (the GKI driver is
 *   built in) whose only consumer supply is "vdd" of "lunar_res_dev". It is
 *   always on, so the consumer's enable and disable only count.
 * - The software platform device "lunar_res_dev" with a driver_override for
 *   lunar_res, so the Rust driver probes it although it has no OF node.
 *
 * The regulator device probes asynchronously, and its consumer supply only
 * exists once it is registered: a consumer that probes earlier gets the dummy
 * regulator, not -EPROBE_DEFER. So the consumer device is added only after
 * wait_for_device_probe() and a check that the regulator is bound.
 */

#include <linux/clk-provider.h>
#include <linux/clkdev.h>
#include <linux/device.h>
#include <linux/err.h>
#include <linux/platform_device.h>
#include <linux/regulator/fixed.h>
#include <linux/regulator/machine.h>
#include <linux/slab.h>
#include <linux/string.h>
#include <linux/version.h>
#include "lunar_res_soft.h"

#define LUNAR_RES_DEV "lunar_res_dev"
#define LUNAR_RES_RATE 19200000
#define LUNAR_RES_UV 1800000

struct lunar_res_soft {
	struct clk_hw *clk;
	struct clk_lookup *lookup;
	struct platform_device *reg;
	struct platform_device *pdev;
};

static struct regulator_consumer_supply lunar_res_supply =
	REGULATOR_SUPPLY("vdd", LUNAR_RES_DEV);

static struct regulator_init_data lunar_res_init_data = {
	.constraints = {
		.always_on = 1,
	},
	.consumer_supplies = &lunar_res_supply,
	.num_consumer_supplies = 1,
};

static struct fixed_voltage_config lunar_res_reg_cfg = {
	.supply_name = "lunar_res_vdd",
	.microvolts = LUNAR_RES_UV,
	.enabled_at_boot = 1,
	.init_data = &lunar_res_init_data,
};

static struct platform_device *lunar_res_add_regulator(void)
{
	struct platform_device *pdev;
	int ret;

	pdev = platform_device_alloc("reg-fixed-voltage", PLATFORM_DEVID_AUTO);
	if (!pdev)
		return ERR_PTR(-ENOMEM);
	/* Copied; init_data still points to the static data above. */
	ret = platform_device_add_data(pdev, &lunar_res_reg_cfg,
				       sizeof(lunar_res_reg_cfg));
	if (!ret)
		ret = platform_device_add(pdev);
	if (ret) {
		platform_device_put(pdev);
		return ERR_PTR(ret);
	}
	return pdev;
}

static struct platform_device *lunar_res_add_device(void)
{
	static const char driver[] = "lunar_res";
	struct platform_device *pdev;
	int ret;

	pdev = platform_device_alloc(LUNAR_RES_DEV, PLATFORM_DEVID_NONE);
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

void *lunar_res_soft_add(void)
{
	struct lunar_res_soft *soft;
	int ret;

	soft = kzalloc(sizeof(*soft), GFP_KERNEL);
	if (!soft)
		return ERR_PTR(-ENOMEM);

	soft->clk = clk_hw_register_fixed_rate(NULL, "lunar_res_clk", NULL, 0,
					       LUNAR_RES_RATE);
	if (IS_ERR(soft->clk)) {
		ret = PTR_ERR(soft->clk);
		goto err_free;
	}
	soft->lookup = clkdev_hw_create(soft->clk, NULL, "%s", LUNAR_RES_DEV);
	if (!soft->lookup) {
		ret = -ENOMEM;
		goto err_clk;
	}
	soft->reg = lunar_res_add_regulator();
	if (IS_ERR(soft->reg)) {
		ret = PTR_ERR(soft->reg);
		goto err_lookup;
	}
	wait_for_device_probe();
	if (!device_is_bound(&soft->reg->dev)) {
		ret = -ENODEV;
		goto err_reg;
	}
	soft->pdev = lunar_res_add_device();
	if (IS_ERR(soft->pdev)) {
		ret = PTR_ERR(soft->pdev);
		goto err_reg;
	}
	pr_info("lunar_res: soft resources added (clk %d Hz, vdd %d uV)\n",
		LUNAR_RES_RATE, LUNAR_RES_UV);
	return soft;

err_reg:
	platform_device_unregister(soft->reg);
err_lookup:
	clkdev_drop(soft->lookup);
err_clk:
	clk_hw_unregister_fixed_rate(soft->clk);
err_free:
	kfree(soft);
	return ERR_PTR(ret);
}

void lunar_res_soft_del(void *p)
{
	struct lunar_res_soft *soft = p;

	platform_device_unregister(soft->pdev);
	platform_device_unregister(soft->reg);
	clkdev_drop(soft->lookup);
	clk_hw_unregister_fixed_rate(soft->clk);
	kfree(soft);
	pr_info("lunar_res: soft resources removed\n");
}

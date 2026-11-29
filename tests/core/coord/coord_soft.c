// SPDX-License-Identifier: GPL-2.0
/*
 * Fake power supplies of the core coordination test.
 *
 * The property values live here; every change sends power_supply_changed()
 * (also when the value stays the same). get_property() calls are counted
 * only while core/state's notifier runs: two notifiers of this file, one
 * before it and one after it on the power_supply chain, open and close the
 * window, so the reads of the LED triggers before the chain and of the
 * uevent after it do not count.
 */

#include <linux/atomic.h>
#include <linux/err.h>
#include <linux/mutex.h>
#include <linux/notifier.h>
#include <linux/platform_device.h>
#include <linux/power_supply.h>

#include "coord_soft.h"

static struct platform_device *coord_pdev;
static struct power_supply *coord_usb, *coord_wls, *coord_bat;
static int coord_usb_online, coord_wls_online;
static int coord_bat_status = POWER_SUPPLY_STATUS_DISCHARGING;
static atomic64_t coord_queries;
static atomic_t coord_counting;
/* Serializes the commands. */
static DEFINE_MUTEX(coord_soft_lock);

static enum power_supply_property coord_online_props[] = {
	POWER_SUPPLY_PROP_ONLINE,
};

static enum power_supply_property coord_bat_props[] = {
	POWER_SUPPLY_PROP_STATUS,
};

static int coord_get(struct power_supply *psy, enum power_supply_property psp,
		     union power_supply_propval *val);

static const struct power_supply_desc coord_usb_desc = {
	.name = "lunar_test_usb",
	.type = POWER_SUPPLY_TYPE_USB,
	.properties = coord_online_props,
	.num_properties = ARRAY_SIZE(coord_online_props),
	.get_property = coord_get,
};

static const struct power_supply_desc coord_wls_desc = {
	.name = "lunar_test_wls",
	.type = POWER_SUPPLY_TYPE_WIRELESS,
	.properties = coord_online_props,
	.num_properties = ARRAY_SIZE(coord_online_props),
	.get_property = coord_get,
};

static const struct power_supply_desc coord_bat_desc = {
	.name = "lunar_test_bat",
	.type = POWER_SUPPLY_TYPE_BATTERY,
	.properties = coord_bat_props,
	.num_properties = ARRAY_SIZE(coord_bat_props),
	.get_property = coord_get,
};

static int coord_get(struct power_supply *psy, enum power_supply_property psp,
		     union power_supply_propval *val)
{
	if (atomic_read(&coord_counting))
		atomic64_inc(&coord_queries);
	if (psy->desc == &coord_bat_desc) {
		if (psp != POWER_SUPPLY_PROP_STATUS)
			return -EINVAL;
		val->intval = READ_ONCE(coord_bat_status);
		return 0;
	}
	if (psp != POWER_SUPPLY_PROP_ONLINE)
		return -EINVAL;
	val->intval = psy->desc == &coord_usb_desc ?
			      READ_ONCE(coord_usb_online) :
			      READ_ONCE(coord_wls_online);
	return 0;
}

static int coord_open(struct notifier_block *nb, unsigned long event,
		      void *data)
{
	atomic_set(&coord_counting, 1);
	return NOTIFY_DONE;
}

static int coord_close(struct notifier_block *nb, unsigned long event,
		       void *data)
{
	atomic_set(&coord_counting, 0);
	return NOTIFY_DONE;
}

/* core/state's notifier has priority 0. */
static struct notifier_block coord_open_nb = {
	.notifier_call = coord_open,
	.priority = 1,
};

static struct notifier_block coord_close_nb = {
	.notifier_call = coord_close,
	.priority = -1,
};

static struct power_supply *coord_register(const struct power_supply_desc *d)
{
	return power_supply_register(&coord_pdev->dev, d, NULL);
}

int lunar_coord_soft_add(void)
{
	int ret;

	ret = power_supply_reg_notifier(&coord_open_nb);
	if (ret)
		return ret;
	ret = power_supply_reg_notifier(&coord_close_nb);
	if (ret)
		goto open;

	coord_pdev = platform_device_register_simple("lunar_coord_test", -1,
						     NULL, 0);
	if (IS_ERR(coord_pdev)) {
		ret = PTR_ERR(coord_pdev);
		goto close;
	}
	coord_usb = coord_register(&coord_usb_desc);
	if (IS_ERR(coord_usb)) {
		ret = PTR_ERR(coord_usb);
		goto pdev;
	}
	coord_wls = coord_register(&coord_wls_desc);
	if (IS_ERR(coord_wls)) {
		ret = PTR_ERR(coord_wls);
		goto usb;
	}
	coord_bat = coord_register(&coord_bat_desc);
	if (IS_ERR(coord_bat)) {
		ret = PTR_ERR(coord_bat);
		goto wls;
	}
	return 0;

wls:
	power_supply_unregister(coord_wls);
usb:
	power_supply_unregister(coord_usb);
pdev:
	platform_device_unregister(coord_pdev);
close:
	power_supply_unreg_notifier(&coord_close_nb);
open:
	power_supply_unreg_notifier(&coord_open_nb);
	return ret;
}

void lunar_coord_soft_usb(int online)
{
	mutex_lock(&coord_soft_lock);
	WRITE_ONCE(coord_usb_online, online);
	power_supply_changed(coord_usb);
	mutex_unlock(&coord_soft_lock);
}

int lunar_coord_soft_wls(int cmd)
{
	struct power_supply *psy;
	int ret = 0;

	mutex_lock(&coord_soft_lock);
	switch (cmd) {
	case 0:
	case 1:
		if (!coord_wls) {
			ret = -ENODEV;
			break;
		}
		WRITE_ONCE(coord_wls_online, cmd);
		power_supply_changed(coord_wls);
		break;
	case 2:
		if (!coord_wls) {
			ret = -ENODEV;
			break;
		}
		power_supply_unregister(coord_wls);
		coord_wls = NULL;
		break;
	default:
		if (coord_wls) {
			ret = -EEXIST;
			break;
		}
		WRITE_ONCE(coord_wls_online, 0);
		psy = coord_register(&coord_wls_desc);
		if (IS_ERR(psy))
			ret = PTR_ERR(psy);
		else
			coord_wls = psy;
		break;
	}
	mutex_unlock(&coord_soft_lock);
	return ret;
}

void lunar_coord_soft_bat(int status)
{
	mutex_lock(&coord_soft_lock);
	WRITE_ONCE(coord_bat_status, status);
	power_supply_changed(coord_bat);
	mutex_unlock(&coord_soft_lock);
}

u64 lunar_coord_soft_queries(void)
{
	return atomic64_read(&coord_queries);
}

// SPDX-License-Identifier: GPL-2.0-only
/*
 * Test fixture: a stand-in for the stock Qualcomm socinfo module in QEMU.
 * The stock module reads the SoC ID from shared memory, registers a SoC
 * device with family "Snapdragon" and, as machine, the name of that ID, and
 * returns the same name from socinfo_get_id_string(). This one takes the
 * name from the machine parameter. The export keeps the stock prototype and
 * export kind, so its symbol version is the one that sched_walt.ko imports.
 */

#define pr_fmt(fmt) "socinfo: " fmt

#include <linux/err.h>
#include <linux/export.h>
#include <linux/init.h>
#include <linux/module.h>
#include <linux/moduleparam.h>
#include <linux/sys_soc.h>

#include "socinfo.h"

static char *family = "Snapdragon";
module_param(family, charp, 0444);
MODULE_PARM_DESC(family, "Family of the SoC device; empty: none");

static char *machine = "CANOE";
module_param(machine, charp, 0444);
MODULE_PARM_DESC(
	machine,
	"Machine name of the SoC device and the value of socinfo_get_id_string(); empty: the device tree model, and NULL");

static struct soc_device_attribute test_socinfo_attr;
static struct soc_device *test_socinfo_dev;

static const char *test_socinfo_value(const char *value)
{
	return value && *value ? value : NULL;
}

const char *socinfo_get_id_string(void)
{
	return test_socinfo_value(machine);
}
EXPORT_SYMBOL(socinfo_get_id_string);

static int __init test_socinfo_init(void)
{
	test_socinfo_attr.family = test_socinfo_value(family);
	test_socinfo_attr.machine = test_socinfo_value(machine);
	test_socinfo_dev = soc_device_register(&test_socinfo_attr);
	if (IS_ERR(test_socinfo_dev))
		return PTR_ERR(test_socinfo_dev);
	pr_info("registered family=%s machine=%s\n",
		test_socinfo_attr.family ?: "(none)",
		test_socinfo_attr.machine ?: "(none)");
	return 0;
}
module_init(test_socinfo_init);

static void __exit test_socinfo_exit(void)
{
	soc_device_unregister(test_socinfo_dev);
}
module_exit(test_socinfo_exit);

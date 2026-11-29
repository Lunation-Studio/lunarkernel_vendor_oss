// SPDX-License-Identifier: GPL-2.0-only
/*
 * Test fixture for the built-in form of kernel/sched/walt in QEMU. On a
 * phone the first load of the stock sched-walt.ko, which the kernel
 * blocklist stops, starts the built-in WALT. QEMU has no stock modules, and
 * the build refuses a module of ours with a blocked name, so any write to
 * /proc/lunar_test_walt_start runs the same start through the blocklist,
 * which runs it once and makes every later caller wait for that one. Only a
 * caller that may load modules can write, as for the load it stands in for;
 * only QEMU test profiles, never a phone image, build it in.
 */

#define pr_fmt(fmt) "lunar_test_walt_start: " fmt

#include <linux/capability.h>
#include <linux/errno.h>
#include <linux/fs.h>
#include <linux/init.h>
#include <linux/lunar_module_blocklist.h>
#include <linux/printk.h>
#include <linux/proc_fs.h>

#define LUNAR_TEST_WALT_NAME "sched_walt"

static ssize_t lunar_test_walt_start_write(struct file *file,
					   const char __user *buf, size_t count,
					   loff_t *ppos)
{
	if (!capable(CAP_SYS_MODULE))
		return -EPERM;
	if (!lunar_module_blocked(LUNAR_TEST_WALT_NAME))
		return -ENOENT;
	pr_info("starting %s\n", LUNAR_TEST_WALT_NAME);
	lunar_module_blocklist_run_init(LUNAR_TEST_WALT_NAME);
	return count;
}

static const struct proc_ops lunar_test_walt_start_ops = {
	.proc_write = lunar_test_walt_start_write,
	.proc_lseek = noop_llseek,
};

static int __init lunar_test_walt_start_init(void)
{
	if (!proc_create("lunar_test_walt_start", 0200, NULL,
			 &lunar_test_walt_start_ops))
		return -ENOMEM;
	return 0;
}
late_initcall(lunar_test_walt_start_init);

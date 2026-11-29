// SPDX-License-Identifier: GPL-2.0
/*
 * Xiaomi SFI tag limit (block/blk-mq-tag.c, patches/android16-6.12/0001):
 * whether the current task is in a cpuset whose name starts with
 * "background", as the Xiaomi stock 6.12 kernel checks it.
 * With core/ctx, bg_source selects the check and exposes statistics.
 *
 * Kept out of block/ because the cgroup types it pulls in would change the
 * CRCs of the symbols exported from blk-mq-tag.c.
 */
#include <linux/cgroup.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/string.h>
#ifdef CONFIG_LUNAR_CORE_CTX
#include <linux/init.h>
#include <linux/sysctl.h>
#include <lunar/ctx.h>
#include <lunar/stats.h>
#endif
#include <lunar/rust_cgroup.h>
#include <../block/blk.h>

static bool sfi_stock_background(void)
{
	char name[16];
	int match;

	/*
	 * Top-level cpusets are answered by the lunar crate's lockless name
	 * cache. The root's empty name and the stock "/" both fail the match.
	 */
	match = lunar_rust_helper_shim_cpuset_name_match("background", true);
	if (match >= 0)
		return match;

	/*
	 * kernfs frees a renamed node's old name without waiting for RCU, so
	 * copy it under kernfs_rename_lock instead of reading kn->name. The
	 * cgroup and its node stay valid under rcu_read_lock().
	 */
	rcu_read_lock();
	cgroup_name(task_css(current, cpuset_cgrp_id)->cgroup, name,
		    sizeof(name));
	rcu_read_unlock();

	return !strncmp(name, "background", 10);
}

#ifdef CONFIG_LUNAR_CORE_CTX
#define SFI_BG_SOURCE_DEFAULT 2

static unsigned int sfi_bg_source = SFI_BG_SOURCE_DEFAULT;
// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table sfi_bg_sysctls[] = {
	{
		.procname = "bg_source",
		.data = &sfi_bg_source,
		.maxlen = sizeof(unsigned int),
		.mode = 0644,
		.proc_handler = proc_douintvec_minmax,
		.extra1 = SYSCTL_ZERO,
		.extra2 = SYSCTL_TWO,
	},
};

enum sfi_bg_counter {
	SFI_BG_CALLS,
	SFI_BG_CORE,
	SFI_BG_UNKNOWN,
	SFI_BG_STOCK_ONLY,
	SFI_BG_CORE_ONLY,
};

static const char *const sfi_bg_names[] = {
	"bg_calls", "bg_core", "bg_unknown", "bg_stock_only", "bg_core_only",
};

static DEFINE_PER_CPU(u64[5], sfi_bg_values);
static struct lunar_stats_file sfi_bg_stats = {
	.names = sfi_bg_names,
	.nr = ARRAY_SIZE(sfi_bg_names),
	.values = (u64 __percpu *)&sfi_bg_values,
};

static int __init sfi_bg_init(void)
{
	struct lunar_stats_dir *dir;
	int ret;

	if (!register_sysctl("lunar/block/sfi_tag_limit", sfi_bg_sysctls))
		pr_warn("sfi: bg_source sysctl registration failed: %d\n",
			-ENOMEM);
	dir = lunar_stats_dir_get("block", "sfi_tag_limit");
	if (!dir) {
		pr_warn("sfi: background stats registration failed: %d\n",
			-ENOMEM);
		return 0;
	}
	ret = lunar_stats_file_add(dir, &sfi_bg_stats);
	if (ret)
		pr_warn("sfi: background stats registration failed: %d\n", ret);
	lunar_stats_dir_put(dir);
	return 0;
}
late_initcall(sfi_bg_init);
#endif

bool lunar_sfi_background_task(void)
{
#ifdef CONFIG_LUNAR_CORE_CTX
	unsigned int source = READ_ONCE(sfi_bg_source);
	enum lunar_ctx_group group;
	bool stock;

	if (source != 1 && source != 2)
		return sfi_stock_background();
	lunar_stats_inc(&sfi_bg_stats, SFI_BG_CALLS);
	group = lunar_ctx_group(current);
	if (source == 1) {
		if (group == LUNAR_CTX_GROUP_UNKNOWN) {
			lunar_stats_inc(&sfi_bg_stats, SFI_BG_UNKNOWN);
			return sfi_stock_background();
		}
		lunar_stats_inc(&sfi_bg_stats, SFI_BG_CORE);
		return group == LUNAR_CTX_GROUP_BACKGROUND;
	}
	stock = sfi_stock_background();
	if (group == LUNAR_CTX_GROUP_UNKNOWN)
		lunar_stats_inc(&sfi_bg_stats, SFI_BG_UNKNOWN);
	else if ((group == LUNAR_CTX_GROUP_BACKGROUND) != stock)
		lunar_stats_inc(&sfi_bg_stats,
				stock ? SFI_BG_STOCK_ONLY : SFI_BG_CORE_ONLY);
	return stock;
#else
	return sfi_stock_background();
#endif
}

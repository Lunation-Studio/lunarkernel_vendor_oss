// SPDX-License-Identifier: GPL-2.0
/*
 * Statistics of the lunar core.
 *
 * Directories /sys/kernel/lunar/<subsys>/<feature>/ are created on first
 * use and removed with their last reference; each may hold one "stats"
 * file whose lines are "<name> <sum over possible CPUs>". The static key
 * lunar_stats_overhead, switched by /proc/sys/lunar/core/stats/overhead,
 * turns on the timing pairs of the features.
 */

#define pr_fmt(fmt) "lunar: stats: " fmt

#include <linux/cpumask.h>
#include <linux/init.h>
#include <linux/jump_label.h>
#include <linux/kobject.h>
#include <linux/list.h>
#include <linux/mutex.h>
#include <linux/percpu.h>
#include <linux/slab.h>
#include <linux/string.h>
#include <linux/sysctl.h>
#include <linux/sysfs.h>
#include <lunar/info.h>
#include <lunar/stats.h>

#define LUNAR_STATS_NAME_MAX 32

struct lunar_stats_dir {
	struct kobject *kobj;
	/* The <subsys> directory of a <feature> directory, NULL for <subsys>. */
	struct lunar_stats_dir *parent;
	unsigned int refs;
	struct list_head node;
	struct list_head files;
	char name[LUNAR_STATS_NAME_MAX];
};

DEFINE_STATIC_KEY_FALSE(lunar_stats_overhead);

static DEFINE_MUTEX(lunar_stats_lock);
static LIST_HEAD(lunar_stats_dirs);

static bool lunar_stats_name_ok(const char *name)
{
	size_t len = strnlen(name, LUNAR_STATS_NAME_MAX);
	size_t i;

	if (!len || len >= LUNAR_STATS_NAME_MAX)
		return false;
	for (i = 0; i < len; i++) {
		char c = name[i];

		if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
		      c == '_'))
			return false;
	}
	return true;
}

static struct lunar_stats_dir *lunar_stats_find(struct lunar_stats_dir *parent,
						const char *name)
{
	struct lunar_stats_dir *dir;

	list_for_each_entry(dir, &lunar_stats_dirs, node)
		if (dir->parent == parent && !strcmp(dir->name, name))
			return dir;
	return NULL;
}

/* Takes a reference on the existing or new directory; lock held. */
static struct lunar_stats_dir *
lunar_stats_get_one(struct lunar_stats_dir *parent, const char *name)
{
	struct kobject *pkobj = parent ? parent->kobj : lunar_info_kobj();
	struct lunar_stats_dir *dir;

	dir = lunar_stats_find(parent, name);
	if (dir) {
		dir->refs++;
		return dir;
	}
	if (!pkobj)
		return NULL;

	dir = kzalloc(sizeof(*dir), GFP_KERNEL);
	if (!dir)
		return NULL;
	strscpy(dir->name, name, sizeof(dir->name));
	dir->kobj = kobject_create_and_add(dir->name, pkobj);
	if (!dir->kobj) {
		kfree(dir);
		return NULL;
	}
	dir->parent = parent;
	dir->refs = 1;
	INIT_LIST_HEAD(&dir->files);
	list_add_tail(&dir->node, &lunar_stats_dirs);
	return dir;
}

/* Drops a reference and, with the last one, the parent's; lock held. */
static void lunar_stats_put_one(struct lunar_stats_dir *dir)
{
	while (dir && !--dir->refs) {
		struct lunar_stats_dir *parent = dir->parent;

		WARN_ON(!list_empty(&dir->files));
		list_del(&dir->node);
		kobject_put(dir->kobj);
		kfree(dir);
		dir = parent;
	}
}

struct lunar_stats_dir *lunar_stats_dir_get(const char *subsys,
					    const char *feature)
{
	struct lunar_stats_dir *top, *dir = NULL;

	if (!lunar_stats_name_ok(subsys) || !lunar_stats_name_ok(feature))
		return NULL;

	mutex_lock(&lunar_stats_lock);
	top = lunar_stats_get_one(NULL, subsys);
	if (top) {
		dir = lunar_stats_get_one(top, feature);
		/* A feature directory holds one reference on its parent. */
		if (!dir || dir->refs > 1)
			lunar_stats_put_one(top);
	}
	mutex_unlock(&lunar_stats_lock);
	return dir;
}

void lunar_stats_dir_put(struct lunar_stats_dir *dir)
{
	if (!dir)
		return;
	mutex_lock(&lunar_stats_lock);
	lunar_stats_put_one(dir);
	mutex_unlock(&lunar_stats_lock);
}

struct kobject *lunar_stats_dir_kobj(struct lunar_stats_dir *dir)
{
	return dir->kobj;
}

u64 lunar_stats_sum(const struct lunar_stats_file *file, unsigned int idx)
{
	u64 sum = 0;
	int cpu;

	if (idx >= file->nr)
		return 0;
	for_each_possible_cpu(cpu)
		sum += READ_ONCE(*per_cpu_ptr(file->values + idx, cpu));
	return sum;
}

static ssize_t lunar_stats_show(struct kobject *kobj,
				struct kobj_attribute *attr, char *buf)
{
	struct lunar_stats_file *file =
		container_of(attr, struct lunar_stats_file, attr);
	unsigned int i;
	int len = 0;

	if (file->flush)
		file->flush(file);
	for (i = 0; i < file->nr; i++)
		len += sysfs_emit_at(buf, len, "%s %llu\n", file->names[i],
				     lunar_stats_sum(file, i));
	return len;
}

int lunar_stats_file_add(struct lunar_stats_dir *dir,
			 struct lunar_stats_file *file)
{
	unsigned int i;
	int ret;

	if (!dir || !file->nr || !file->names || !file->values)
		return -EINVAL;
	for (i = 0; i < file->nr; i++)
		if (!file->names[i] || !lunar_stats_name_ok(file->names[i]))
			return -EINVAL;

	sysfs_attr_init(&file->attr.attr);
	file->attr.attr.name = "stats";
	file->attr.attr.mode = 0400;
	file->attr.show = lunar_stats_show;
	file->attr.store = NULL;

	mutex_lock(&lunar_stats_lock);
	if (!list_empty(&dir->files)) {
		ret = -EEXIST;
		goto out;
	}
	ret = sysfs_create_file(dir->kobj, &file->attr.attr);
	if (ret)
		goto out;
	/* The file keeps its directory. */
	dir->refs++;
	list_add_tail(&file->node, &dir->files);
out:
	mutex_unlock(&lunar_stats_lock);
	return ret;
}

void lunar_stats_file_remove(struct lunar_stats_dir *dir,
			     struct lunar_stats_file *file)
{
	if (!dir)
		return;
	/* Waits for running reads of the file. */
	sysfs_remove_file(dir->kobj, &file->attr.attr);
	mutex_lock(&lunar_stats_lock);
	list_del(&file->node);
	lunar_stats_put_one(dir);
	mutex_unlock(&lunar_stats_lock);
}

static DEFINE_MUTEX(lunar_stats_overhead_lock);

static int lunar_stats_overhead_handler(const struct ctl_table *table,
					int write, void *buffer, size_t *lenp,
					loff_t *ppos)
{
	int value;
	const struct ctl_table tmp = {
		.data = &value,
		.maxlen = sizeof(value),
		.mode = table->mode,
		.extra1 = SYSCTL_ZERO,
		.extra2 = SYSCTL_ONE,
	};
	int ret;

	mutex_lock(&lunar_stats_overhead_lock);
	value = static_key_enabled(&lunar_stats_overhead);
	ret = proc_dointvec_minmax(&tmp, write, buffer, lenp, ppos);
	if (!ret && write) {
		if (value)
			static_branch_enable(&lunar_stats_overhead);
		else
			static_branch_disable(&lunar_stats_overhead);
	}
	mutex_unlock(&lunar_stats_overhead_lock);
	return ret;
}

// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table lunar_stats_sysctls[] = {
	{
		.procname = "overhead",
		.maxlen = sizeof(int),
		.mode = 0644,
		.proc_handler = lunar_stats_overhead_handler,
	},
};

static int __init lunar_stats_init(void)
{
	if (!register_sysctl("lunar/core/stats", lunar_stats_sysctls))
		pr_warn("cannot register /proc/sys/lunar/core/stats\n");
	return 0;
}
device_initcall(lunar_stats_init);

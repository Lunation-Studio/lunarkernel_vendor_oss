// SPDX-License-Identifier: GPL-2.0
/*
 * Names of the modules the kernel refuses to load without an error.
 * The build tool puts them in CONFIG_LUNAR_MODULE_BLOCKLIST_NAMES.
 */

#include <linux/errno.h>
#include <linux/lunar_module_blocklist.h>
#include <linux/mutex.h>
#include <linux/printk.h>
#include <linux/string.h>

#ifndef CONFIG_LUNAR_MODULE_BLOCKLIST_NAMES
#define CONFIG_LUNAR_MODULE_BLOCKLIST_NAMES ""
#endif

static const char lunar_blocked_names[] = CONFIG_LUNAR_MODULE_BLOCKLIST_NAMES;
static DEFINE_MUTEX(lunar_init_lock);
static struct lunar_module_blocklist_init *lunar_inits;

bool lunar_module_blocked(const char *name)
{
	const char *p;
	size_t len, name_len;

	if (!name)
		return false;

	name_len = strlen(name);
	for (p = lunar_blocked_names; *p; p += len) {
		len = strcspn(p, ",");
		if (name_len == len && !memcmp(name, p, len))
			return true;
		if (p[len] == ',')
			len++;
	}
	return false;
}

int lunar_module_blocklist_register(struct lunar_module_blocklist_init *entry)
{
	struct lunar_module_blocklist_init *p;
	int ret = 0;

	if (!entry || !entry->name || !entry->init)
		return -EINVAL;
	if (!lunar_module_blocked(entry->name))
		return -ENOENT;

	mutex_lock(&lunar_init_lock);
	for (p = lunar_inits; p; p = p->next) {
		if (!strcmp(p->name, entry->name)) {
			ret = -EEXIST;
			goto out;
		}
	}
	init_completion(&entry->done);
	entry->started = false;
	entry->next = lunar_inits;
	lunar_inits = entry;
out:
	mutex_unlock(&lunar_init_lock);
	return ret;
}

void lunar_module_blocklist_run_init(const char *name)
{
	struct lunar_module_blocklist_init *entry;
	int ret;

	if (!name)
		return;

	mutex_lock(&lunar_init_lock);
	for (entry = lunar_inits; entry; entry = entry->next)
		if (!strcmp(entry->name, name))
			break;
	if (!entry) {
		mutex_unlock(&lunar_init_lock);
		return;
	}
	if (entry->started) {
		mutex_unlock(&lunar_init_lock);
		wait_for_completion(&entry->done);
		return;
	}
	entry->started = true;
	mutex_unlock(&lunar_init_lock);

	/* No registry or module_mutex held across the sleepable callback. */
	ret = entry->init();
	if (ret)
		pr_err("lunar: builtin replacement for %s failed to initialize: %d\n",
		       name, ret);
	complete_all(&entry->done);
}

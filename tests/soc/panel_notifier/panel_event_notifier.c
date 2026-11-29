// SPDX-License-Identifier: GPL-2.0-only
/*
 * Test fixture: a stand-in for the stock Qualcomm panel_event_notifier
 * module, with its name, exports and checks: nine client slots under a
 * mutex, -EINVAL for a bad tag, handler or client, ERR_PTR(-EEXIST) for a
 * taken slot, and a trigger that compares the panel of each slot, logs a
 * tag mismatch and calls the handler after unlocking. Unregistering does
 * not wait for a running handler; the last unregistered handler is kept so
 * that a late call can be simulated.
 *
 * /proc/lunar_test_panel_notifier takes "trigger <client> <type> <early>",
 * "trigger_as <client> <tag> <type>", "trigger_stale <type>",
 * "occupy <client>" and "release <client>", and shows one line
 * "slot <i> <used> <tag> <calls> <regs>" per slot and "mismatch <n>".
 */

#define pr_fmt(fmt) "panel_event_notifier: " fmt

#include <linux/err.h>
#include <linux/export.h>
#include <linux/init.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/moduleparam.h>
#include <linux/mutex.h>
#include <linux/proc_fs.h>
#include <linux/seq_file.h>
#include <linux/string.h>
#include <linux/uaccess.h>
#include <lunar/panel_state.h>

#include "test_exports.h"

#define LUNAR_TEST_PANEL_PROC "lunar_test_panel_notifier"

struct lunar_test_panel_entry {
	panel_event_notifier_handler handler;
	void *pvt_data;
	struct drm_panel *panel;
	enum panel_event_notifier_tag tag;
	/* Handler calls by trigger. */
	unsigned long calls;
	/* Registrations so far. */
	unsigned long regs;
	/* Taken by occupy, not by a caller of register. */
	bool occupied;
};

static struct lunar_test_panel_entry
	lunar_test_panel_entries[PANEL_EVENT_NOTIFIER_CLIENT_MAX];
static DEFINE_MUTEX(lunar_test_panel_lock);
static unsigned long lunar_test_panel_mismatches;

/* The last entry a caller unregistered, under the lock. */
static struct {
	panel_event_notifier_handler handler;
	void *pvt_data;
	struct drm_panel *panel;
	enum panel_event_notifier_tag tag;
} lunar_test_panel_stale;

static int occupy = -1;
module_param(occupy, int, 0400);
MODULE_PARM_DESC(occupy, "Client slot to take at load time; -1: none");

static bool lunar_test_panel_valid_tag(enum panel_event_notifier_tag tag)
{
	return tag == PANEL_EVENT_NOTIFICATION_PRIMARY ||
	       tag == PANEL_EVENT_NOTIFICATION_SECONDARY;
}

void *panel_event_notifier_register(enum panel_event_notifier_tag tag,
				    enum panel_event_notifier_client client,
				    struct drm_panel *panel,
				    panel_event_notifier_handler handler,
				    void *pvt_data)
{
	struct lunar_test_panel_entry *entry;

	if (!lunar_test_panel_valid_tag(tag) || !handler) {
		pr_err("Invalid tag or handler\n");
		return ERR_PTR(-EINVAL);
	}
	if ((unsigned int)client >= PANEL_EVENT_NOTIFIER_CLIENT_MAX) {
		pr_err("Invalid client handle %d\n", client);
		return ERR_PTR(-EINVAL);
	}
	mutex_lock(&lunar_test_panel_lock);
	entry = &lunar_test_panel_entries[client];
	if (entry->handler) {
		mutex_unlock(&lunar_test_panel_lock);
		return ERR_PTR(-EEXIST);
	}
	entry->handler = handler;
	entry->pvt_data = pvt_data;
	entry->panel = panel;
	entry->tag = tag;
	entry->regs++;
	mutex_unlock(&lunar_test_panel_lock);
	return entry;
}
EXPORT_SYMBOL(panel_event_notifier_register);

static void lunar_test_panel_clear(struct lunar_test_panel_entry *entry)
{
	entry->handler = NULL;
	entry->pvt_data = NULL;
	entry->panel = NULL;
	entry->tag = PANEL_EVENT_NOTIFICATION_NONE;
	entry->occupied = false;
}

void panel_event_notifier_unregister(void *cookie)
{
	struct lunar_test_panel_entry *entry = cookie;

	if (!entry)
		return;
	mutex_lock(&lunar_test_panel_lock);
	lunar_test_panel_stale.handler = entry->handler;
	lunar_test_panel_stale.pvt_data = entry->pvt_data;
	lunar_test_panel_stale.panel = entry->panel;
	lunar_test_panel_stale.tag = entry->tag;
	lunar_test_panel_clear(entry);
	mutex_unlock(&lunar_test_panel_lock);
}
EXPORT_SYMBOL(panel_event_notifier_unregister);

void panel_event_notification_trigger(
	enum panel_event_notifier_tag tag,
	struct panel_event_notification *notification)
{
	panel_event_notifier_handler handler;
	struct lunar_test_panel_entry *entry;
	void *pvt_data;
	unsigned int i;

	if (!lunar_test_panel_valid_tag(tag)) {
		pr_err("Invalid panel notifier tag\n");
		return;
	}
	for (i = 0; i < ARRAY_SIZE(lunar_test_panel_entries); i++) {
		entry = &lunar_test_panel_entries[i];
		mutex_lock(&lunar_test_panel_lock);
		if (!entry->handler || entry->panel != notification->panel) {
			mutex_unlock(&lunar_test_panel_lock);
			continue;
		}
		if (entry->tag != tag) {
			pr_err("tag mismatch entry->tag:%d tag:%d\n",
			       entry->tag, tag);
			lunar_test_panel_mismatches++;
			mutex_unlock(&lunar_test_panel_lock);
			continue;
		}
		handler = entry->handler;
		pvt_data = entry->pvt_data;
		entry->calls++;
		mutex_unlock(&lunar_test_panel_lock);
		handler(tag, notification, pvt_data);
	}
}
EXPORT_SYMBOL(panel_event_notification_trigger);

void lunar_test_panel_unlisted(void)
{
}
EXPORT_SYMBOL(lunar_test_panel_unlisted);

void lunar_test_panel_gpl(void)
{
}
EXPORT_SYMBOL_GPL(lunar_test_panel_gpl);

void lunar_test_panel_gpl_listed(void)
{
}
EXPORT_SYMBOL_GPL(lunar_test_panel_gpl_listed);

void lunar_test_panel_wrong_owner(void)
{
}
EXPORT_SYMBOL(lunar_test_panel_wrong_owner);

/* The handler of the slots that occupy takes. */
static void
lunar_test_panel_ignore(enum panel_event_notifier_tag tag,
			struct panel_event_notification *notification,
			void *pvt_data)
{
}

static int lunar_test_panel_occupy(int client)
{
	void *cookie;

	cookie = panel_event_notifier_register(PANEL_EVENT_NOTIFICATION_PRIMARY,
					       client, NULL,
					       lunar_test_panel_ignore, NULL);
	if (IS_ERR(cookie))
		return PTR_ERR(cookie);
	mutex_lock(&lunar_test_panel_lock);
	lunar_test_panel_entries[client].occupied = true;
	mutex_unlock(&lunar_test_panel_lock);
	return 0;
}

/* Frees a slot that occupy took; the stale record stays as it is. */
static int lunar_test_panel_release(int client)
{
	struct lunar_test_panel_entry *entry;
	int ret = -EPERM;

	if (client < 0 || client >= PANEL_EVENT_NOTIFIER_CLIENT_MAX)
		return -EINVAL;
	mutex_lock(&lunar_test_panel_lock);
	entry = &lunar_test_panel_entries[client];
	if (entry->occupied) {
		lunar_test_panel_clear(entry);
		ret = 0;
	}
	mutex_unlock(&lunar_test_panel_lock);
	return ret;
}

/* Triggers with the panel of a registered slot and the given tag. */
static int lunar_test_panel_trigger(int client, int tag, int type, int early)
{
	struct panel_event_notification notification = {
		.notif_type = type,
		.notif_data.early_trigger = early,
	};
	struct lunar_test_panel_entry *entry;

	if (client < 0 || client >= PANEL_EVENT_NOTIFIER_CLIENT_MAX)
		return -EINVAL;
	mutex_lock(&lunar_test_panel_lock);
	entry = &lunar_test_panel_entries[client];
	if (!entry->handler) {
		mutex_unlock(&lunar_test_panel_lock);
		return -ENOENT;
	}
	notification.panel = entry->panel;
	if (tag < 0)
		tag = entry->tag;
	mutex_unlock(&lunar_test_panel_lock);
	panel_event_notification_trigger(tag, &notification);
	return 0;
}

/* Calls the last unregistered handler with its old panel, as a late call. */
static int lunar_test_panel_trigger_stale(int type)
{
	struct panel_event_notification notification = {
		.notif_type = type,
	};
	panel_event_notifier_handler handler;
	enum panel_event_notifier_tag tag;
	void *pvt_data;

	mutex_lock(&lunar_test_panel_lock);
	handler = lunar_test_panel_stale.handler;
	pvt_data = lunar_test_panel_stale.pvt_data;
	notification.panel = lunar_test_panel_stale.panel;
	tag = lunar_test_panel_stale.tag;
	mutex_unlock(&lunar_test_panel_lock);
	if (!handler)
		return -ENOENT;
	handler(tag, &notification, pvt_data);
	return 0;
}

static int lunar_test_panel_command(char *line)
{
	char cmd[16];
	int a, b, c;
	int n;

	n = sscanf(line, "%15s %d %d %d", cmd, &a, &b, &c);
	if (n == 4 && !strcmp(cmd, "trigger"))
		return lunar_test_panel_trigger(a, -1, b, c);
	if (n == 4 && !strcmp(cmd, "trigger_as"))
		return lunar_test_panel_trigger(a, b, c, 0);
	if (n == 2 && !strcmp(cmd, "trigger_stale"))
		return lunar_test_panel_trigger_stale(a);
	if (n == 2 && !strcmp(cmd, "occupy"))
		return lunar_test_panel_occupy(a);
	if (n == 2 && !strcmp(cmd, "release"))
		return lunar_test_panel_release(a);
	return -EINVAL;
}

static ssize_t lunar_test_panel_write(struct file *file,
				      const char __user *ubuf, size_t len,
				      loff_t *pos)
{
	char line[64];
	int ret;

	if (!len || len >= sizeof(line))
		return -EINVAL;
	if (copy_from_user(line, ubuf, len))
		return -EFAULT;
	line[len] = '\0';
	ret = lunar_test_panel_command(line);
	return ret ? ret : len;
}

static int lunar_test_panel_show(struct seq_file *m, void *v)
{
	struct lunar_test_panel_entry *entry;
	unsigned int i;

	mutex_lock(&lunar_test_panel_lock);
	for (i = 0; i < ARRAY_SIZE(lunar_test_panel_entries); i++) {
		entry = &lunar_test_panel_entries[i];
		seq_printf(m, "slot %u %d %d %lu %lu\n", i, !!entry->handler,
			   entry->tag, entry->calls, entry->regs);
	}
	seq_printf(m, "mismatch %lu\n", lunar_test_panel_mismatches);
	mutex_unlock(&lunar_test_panel_lock);
	return 0;
}

static int lunar_test_panel_open(struct inode *inode, struct file *file)
{
	return single_open(file, lunar_test_panel_show, NULL);
}

static const struct proc_ops lunar_test_panel_proc_ops = {
	.proc_open = lunar_test_panel_open,
	.proc_read = seq_read,
	.proc_write = lunar_test_panel_write,
	.proc_lseek = seq_lseek,
	.proc_release = single_release,
};

static int __init lunar_test_panel_init(void)
{
	int ret;

	if (occupy >= 0) {
		ret = lunar_test_panel_occupy(occupy);
		if (ret)
			return ret;
	}
	if (!proc_create(LUNAR_TEST_PANEL_PROC, 0600, NULL,
			 &lunar_test_panel_proc_ops))
		return -ENOMEM;
	return 0;
}
module_init(lunar_test_panel_init);

static void __exit lunar_test_panel_exit(void)
{
	remove_proc_entry(LUNAR_TEST_PANEL_PROC, NULL);
}
module_exit(lunar_test_panel_exit);

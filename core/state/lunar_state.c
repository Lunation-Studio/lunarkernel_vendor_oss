// SPDX-License-Identifier: GPL-2.0
/*
 * State center of the lunar core.
 *
 * Each topic keeps up to LUNAR_STATE_MAX_PROVIDERS providers. The raw value
 * is the value of the highest-priority provider that has reported a known
 * value (the earlier one on a tie) among those that the topic's
 * provider_mask lets through: bit c lets class c through, the class being
 * min(priority / 10, 3). Masked providers still keep what they report. A
 * change of the raw value queues the topic's work, after settle_ms for
 * display and at once for the others.
 * The work makes the raw value the stable one and, when that changed, runs
 * the topic's SRCU notifier chain. Subscribers therefore always run in
 * process context, never under a provider's locks, and back-to-back
 * changes are merged into one notification of the latest value.
 */

#define pr_fmt(fmt) "lunar: state: " fmt

#include <linux/atomic.h>
#include <linux/init.h>
#include <linux/kobject.h>
#include <linux/math64.h>
#include <linux/minmax.h>
#include <linux/notifier.h>
#include <linux/seqlock.h>
#include <linux/spinlock.h>
#include <linux/string.h>
#include <linux/sysctl.h>
#include <linux/sysfs.h>
#include <linux/timekeeping.h>
#include <linux/workqueue.h>
#include <lunar/state.h>
#include <lunar/stats.h>

#include "lunar_state_internal.h"

#define CREATE_TRACE_POINTS
#include "lunar_state_trace.h"

#define LUNAR_STATE_MAX_PROVIDERS 4
#define LUNAR_STATE_NAME_LEN 16
#define LUNAR_STATE_SETTLE_MAX_MS 10000
/* Provider classes: GENERIC, SOC, OEM, TEST (priority / 10, at most 3). */
#define LUNAR_STATE_NR_CLASSES 4
#define LUNAR_STATE_MASK_ALL (BIT(LUNAR_STATE_NR_CLASSES) - 1)

struct lunar_state_item {
	const char *name;
	/*
	 * Protects providers, nr, source and the writes of provider_mask; raw
	 * is written under it too.
	 */
	spinlock_t lock;
	struct lunar_state_provider *providers[LUNAR_STATE_MAX_PROVIDERS];
	unsigned int nr;
	/* The provider classes that take part; the sysctl data. */
	int provider_mask;
	/* Name of the provider that the raw value comes from, or "none". */
	char source[LUNAR_STATE_NAME_LEN];
	atomic64_t raw;
	/* stable and since_ms change together, only in the work. */
	seqcount_t seq;
	atomic64_t stable;
	u32 since_ms;
	atomic_long_t transitions;
	struct delayed_work work;
	struct srcu_notifier_head chain;
	struct kobject *kobj;
};

static struct lunar_state_item lunar_state_items[LUNAR_STATE_NR_TOPICS] = {
	[LUNAR_STATE_DISPLAY] = { .name = "display" },
	[LUNAR_STATE_CHARGING] = { .name = "charging" },
	[LUNAR_STATE_THERMAL] = { .name = "thermal" },
	[LUNAR_STATE_TOP_APP] = { .name = "top_app" },
	[LUNAR_STATE_CATEGORY] = { .name = "category" },
};

static int lunar_state_settle_ms = 500;

static const char *const lunar_state_stat_names[LUNAR_STATE_NR_STATS] = {
	"reports",	  "raw_changes",   "stable_changes",   "notify_runs",
	"settle_rearms",  "provider_adds", "provider_removes", "supply_events",
	"supply_queries", "supply_errors", "supply_ns",	       "supply_timed",
	"notify_ns",	  "notify_timed",  "supply_gone",      "settle_runs",
	"mask_changes",
};

static DEFINE_PER_CPU(u64[LUNAR_STATE_NR_STATS], lunar_state_stat_values);

struct lunar_stats_file lunar_state_stats = {
	.names = lunar_state_stat_names,
	.nr = LUNAR_STATE_NR_STATS,
	.values = (u64 __percpu *)&lunar_state_stat_values,
};

static struct lunar_stats_dir *lunar_state_dir;

static u32 lunar_state_now_ms(void)
{
	u32 ms = div_u64(ktime_get_boot_fast_ns(), NSEC_PER_MSEC);

	return ms ?: 1;
}

static struct lunar_state_item *lunar_state_item(enum lunar_state_topic topic)
{
	if ((unsigned int)topic >= LUNAR_STATE_NR_TOPICS)
		return NULL;
	return &lunar_state_items[topic];
}

static unsigned int lunar_state_class(const struct lunar_state_provider *p)
{
	return min_t(unsigned int, p->priority / 10,
		     LUNAR_STATE_NR_CLASSES - 1);
}

static bool lunar_state_masked(const struct lunar_state_item *it,
			       const struct lunar_state_provider *p)
{
	return !(it->provider_mask & BIT(lunar_state_class(p)));
}

/* Recomputes the raw value; lock held. Returns whether it changed. */
static bool lunar_state_recompute(struct lunar_state_item *it, u32 topic)
{
	struct lunar_state_provider *best = NULL;
	u64 old = atomic64_read(&it->raw), raw;
	unsigned int i;

	for (i = 0; i < it->nr; i++) {
		struct lunar_state_provider *p = it->providers[i];

		if (p->value == LUNAR_STATE_UNKNOWN)
			continue;
		if (lunar_state_masked(it, p))
			continue;
		if (!best || p->priority > best->priority)
			best = p;
	}
	strscpy(it->source, best ? best->name_copy : "none",
		sizeof(it->source));
	raw = best ? best->value : LUNAR_STATE_UNKNOWN;
	if (raw == old)
		return false;

	atomic64_set(&it->raw, raw);
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_RAW_CHANGES);
	trace_lunar_state_change(topic, 0, raw, old, it->source);
	return true;
}

static void lunar_state_queue(struct lunar_state_item *it, u32 topic)
{
	unsigned long delay = 0;

	if (topic == LUNAR_STATE_DISPLAY)
		delay = msecs_to_jiffies(READ_ONCE(lunar_state_settle_ms));
	if (mod_delayed_work(system_unbound_wq, &it->work, delay) &&
	    topic == LUNAR_STATE_DISPLAY)
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_SETTLE_REARMS);
}

static void lunar_state_work(struct work_struct *work)
{
	struct lunar_state_item *it = container_of(
		to_delayed_work(work), struct lunar_state_item, work);
	u32 topic = it - lunar_state_items;
	char source[LUNAR_STATE_NAME_LEN];
	struct lunar_state_event ev;
	unsigned long flags;
	u64 raw, prev, start;
	u32 now;

	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_SETTLE_RUNS);
	raw = atomic64_read(&it->raw);
	prev = atomic64_read(&it->stable);
	if (raw == prev)
		return;

	now = lunar_state_now_ms();
	/* Readers may run in interrupts on this CPU. */
	local_irq_save(flags);
	write_seqcount_begin(&it->seq);
	atomic64_set(&it->stable, raw);
	WRITE_ONCE(it->since_ms, now);
	write_seqcount_end(&it->seq);
	local_irq_restore(flags);
	atomic_long_inc(&it->transitions);
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_STABLE_CHANGES);

	spin_lock_irqsave(&it->lock, flags);
	strscpy(source, it->source, sizeof(source));
	spin_unlock_irqrestore(&it->lock, flags);
	trace_lunar_state_change(topic, 1, raw, prev, source);

	ev = (struct lunar_state_event){
		.topic = topic,
		.since_ms = now,
		.value = raw,
		.prev = prev,
	};
	start = lunar_stats_timed_start();
	srcu_notifier_call_chain(&it->chain, topic, &ev);
	lunar_stats_timed_end(&lunar_state_stats, LUNAR_STATE_STAT_NOTIFY_NS,
			      start);
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_NOTIFY_RUNS);
}

u64 lunar_state_get(enum lunar_state_topic topic)
{
	struct lunar_state_item *it = lunar_state_item(topic);

	return it ? atomic64_read(&it->stable) : LUNAR_STATE_UNKNOWN;
}

u64 lunar_state_get_raw(enum lunar_state_topic topic)
{
	struct lunar_state_item *it = lunar_state_item(topic);

	return it ? atomic64_read(&it->raw) : LUNAR_STATE_UNKNOWN;
}

u32 lunar_state_since_ms(enum lunar_state_topic topic)
{
	struct lunar_state_item *it = lunar_state_item(topic);

	return it ? READ_ONCE(it->since_ms) : 0;
}

bool lunar_state_top_app(struct lunar_state_top_app *out)
{
	struct lunar_state_item *it = &lunar_state_items[LUNAR_STATE_TOP_APP];
	unsigned int seq;
	u64 value;
	u32 since;

	do {
		seq = read_seqcount_begin(&it->seq);
		value = atomic64_read(&it->stable);
		since = READ_ONCE(it->since_ms);
	} while (read_seqcount_retry(&it->seq, seq));

	if (value == LUNAR_STATE_UNKNOWN || (value & LUNAR_TOP_APP_NONE)) {
		*out = (struct lunar_state_top_app){};
		return false;
	}
	out->tgid = LUNAR_TOP_APP_TGID(value);
	out->uid = LUNAR_TOP_APP_UID(value);
	out->since_ms = since;
	return true;
}

int lunar_state_register(enum lunar_state_topic topic,
			 struct notifier_block *nb)
{
	struct lunar_state_item *it = lunar_state_item(topic);

	if (!it)
		return -EINVAL;
	return srcu_notifier_chain_register(&it->chain, nb);
}

int lunar_state_unregister(enum lunar_state_topic topic,
			   struct notifier_block *nb)
{
	struct lunar_state_item *it = lunar_state_item(topic);

	if (!it)
		return -EINVAL;
	/* Waits for running callbacks. */
	return srcu_notifier_chain_unregister(&it->chain, nb);
}

static bool lunar_state_name_ok(const char *name)
{
	size_t len, i;

	if (!name)
		return false;
	len = strnlen(name, LUNAR_STATE_NAME_LEN);
	if (!len || len >= LUNAR_STATE_NAME_LEN)
		return false;
	for (i = 0; i < len; i++) {
		char c = name[i];

		if (!((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') ||
		      c == '_'))
			return false;
	}
	return true;
}

int lunar_state_provider_add(enum lunar_state_topic topic,
			     struct lunar_state_provider *p)
{
	struct lunar_state_item *it = lunar_state_item(topic);
	unsigned long flags;
	int ret = 0;

	if (!it || !lunar_state_name_ok(p->name))
		return -EINVAL;
	memset(p->name_copy, 0, sizeof(p->name_copy));
	strscpy(p->name_copy, p->name, sizeof(p->name_copy));
	p->topic = topic;
	p->reported = false;
	p->value = LUNAR_STATE_UNKNOWN;

	spin_lock_irqsave(&it->lock, flags);
	if (it->nr < LUNAR_STATE_MAX_PROVIDERS)
		it->providers[it->nr++] = p;
	else
		ret = -ENOSPC;
	spin_unlock_irqrestore(&it->lock, flags);
	if (!ret)
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_PROVIDER_ADDS);
	return ret;
}

void lunar_state_provider_remove(struct lunar_state_provider *p)
{
	struct lunar_state_item *it = lunar_state_item(p->topic);
	bool found = false, changed = false;
	unsigned long flags;
	unsigned int i;

	if (!it)
		return;
	spin_lock_irqsave(&it->lock, flags);
	for (i = 0; i < it->nr; i++) {
		if (it->providers[i] != p)
			continue;
		memmove(&it->providers[i], &it->providers[i + 1],
			(it->nr - i - 1) * sizeof(it->providers[0]));
		it->providers[--it->nr] = NULL;
		found = true;
		break;
	}
	if (found)
		changed = lunar_state_recompute(it, p->topic);
	spin_unlock_irqrestore(&it->lock, flags);

	if (!found)
		return;
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_PROVIDER_REMOVES);
	if (changed)
		lunar_state_queue(it, p->topic);
}

void lunar_state_report(struct lunar_state_provider *p, u64 value)
{
	struct lunar_state_item *it = lunar_state_item(p->topic);
	unsigned long flags;
	bool changed;

	if (!it)
		return;
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_REPORTS);
	spin_lock_irqsave(&it->lock, flags);
	p->value = value;
	p->reported = true;
	changed = lunar_state_recompute(it, p->topic);
	spin_unlock_irqrestore(&it->lock, flags);
	if (changed)
		lunar_state_queue(it, p->topic);
}

static const char *const lunar_state_display_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_DISPLAY_OFF] = "off",
	[LUNAR_DISPLAY_DOZE] = "doze",
	[LUNAR_DISPLAY_ON] = "on",
};

static const char *const lunar_state_charging_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_CHARGING_NONE] = "none",
	[LUNAR_CHARGING_WIRED] = "wired",
	[LUNAR_CHARGING_WIRELESS] = "wireless",
};

static const char *const lunar_state_category_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_CATEGORY_GAME] = "game",
	[LUNAR_CATEGORY_VIDEO] = "video",
	[LUNAR_CATEGORY_CAMERA] = "camera",
	[LUNAR_CATEGORY_NAVIGATION] = "navigation",
	[LUNAR_CATEGORY_OTHER] = "other",
};

static const char *lunar_state_pick(const char *const *names, size_t nr,
				    u64 value)
{
	return value < nr ? names[value] : "unknown";
}

static struct lunar_state_item *lunar_state_of_kobj(struct kobject *kobj,
						    u32 *topic)
{
	u32 i;

	for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
		if (READ_ONCE(lunar_state_items[i].kobj) == kobj) {
			*topic = i;
			return &lunar_state_items[i];
		}
	}
	return NULL;
}

static ssize_t value_show(struct kobject *kobj, struct kobj_attribute *attr,
			  char *buf)
{
	struct lunar_state_item *it;
	struct lunar_state_top_app top;
	u32 topic;
	u64 v;

	it = lunar_state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	v = atomic64_read(&it->stable);

	switch (topic) {
	case LUNAR_STATE_DISPLAY:
		return sysfs_emit(
			buf, "%s\n",
			lunar_state_pick(lunar_state_display_names,
					 ARRAY_SIZE(lunar_state_display_names),
					 v));
	case LUNAR_STATE_CHARGING:
		return sysfs_emit(
			buf, "%s %d\n",
			lunar_state_pick(lunar_state_charging_names,
					 ARRAY_SIZE(lunar_state_charging_names),
					 v & LUNAR_CHARGING_KIND_MASK),
			!!(v & LUNAR_CHARGING_ACTIVE));
	case LUNAR_STATE_THERMAL:
		if (v == LUNAR_STATE_UNKNOWN)
			return sysfs_emit(buf, "unknown\n");
		return sysfs_emit(buf, "%llu\n", LUNAR_THERMAL_LEVEL(v));
	case LUNAR_STATE_TOP_APP:
		if (v == LUNAR_STATE_UNKNOWN)
			return sysfs_emit(buf, "unknown\n");
		if (!lunar_state_top_app(&top))
			return sysfs_emit(buf, "none\n");
		return sysfs_emit(buf, "%d %u %u\n", top.tgid, top.uid,
				  top.since_ms);
	default:
		return sysfs_emit(
			buf, "%s\n",
			lunar_state_pick(lunar_state_category_names,
					 ARRAY_SIZE(lunar_state_category_names),
					 v));
	}
}

static ssize_t source_show(struct kobject *kobj, struct kobj_attribute *attr,
			   char *buf)
{
	char source[LUNAR_STATE_NAME_LEN];
	struct lunar_state_item *it;
	unsigned long flags;
	u32 topic;

	it = lunar_state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	spin_lock_irqsave(&it->lock, flags);
	strscpy(source, it->source, sizeof(source));
	spin_unlock_irqrestore(&it->lock, flags);
	return sysfs_emit(buf, "%s\n", source);
}

static ssize_t transitions_show(struct kobject *kobj,
				struct kobj_attribute *attr, char *buf)
{
	struct lunar_state_item *it;
	u32 topic;

	it = lunar_state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	return sysfs_emit(buf, "%lu\n", atomic_long_read(&it->transitions));
}

struct lunar_state_line {
	char name[LUNAR_STATE_NAME_LEN];
	u64 value;
	u8 priority;
	bool masked;
};

static ssize_t providers_show(struct kobject *kobj, struct kobj_attribute *attr,
			      char *buf)
{
	struct lunar_state_line lines[LUNAR_STATE_MAX_PROVIDERS];
	struct lunar_state_item *it;
	unsigned int nr, i;
	unsigned long flags;
	ssize_t len = 0;
	u32 topic;

	it = lunar_state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	/* Copied under the lock, printed after it. */
	spin_lock_irqsave(&it->lock, flags);
	nr = it->nr;
	for (i = 0; i < nr; i++) {
		struct lunar_state_provider *p = it->providers[i];

		strscpy(lines[i].name, p->name_copy, sizeof(lines[i].name));
		lines[i].value = p->value;
		lines[i].priority = p->priority;
		lines[i].masked = lunar_state_masked(it, p);
	}
	spin_unlock_irqrestore(&it->lock, flags);

	for (i = 0; i < nr; i++)
		len += sysfs_emit_at(buf, len, "%s %u %llu %d\n", lines[i].name,
				     lines[i].priority, lines[i].value,
				     lines[i].masked);
	return len;
}

static struct kobj_attribute lunar_state_value_attr =
	__ATTR(value, 0400, value_show, NULL);
static struct kobj_attribute lunar_state_source_attr =
	__ATTR(source, 0400, source_show, NULL);
static struct kobj_attribute lunar_state_transitions_attr =
	__ATTR(transitions, 0400, transitions_show, NULL);
static struct kobj_attribute lunar_state_providers_attr =
	__ATTR(providers, 0400, providers_show, NULL);

static struct attribute *lunar_state_attrs[] = {
	&lunar_state_value_attr.attr,
	&lunar_state_source_attr.attr,
	&lunar_state_transitions_attr.attr,
	&lunar_state_providers_attr.attr,
	NULL,
};

static const struct attribute_group lunar_state_group = {
	.attrs = lunar_state_attrs,
};

static const int lunar_state_settle_max = LUNAR_STATE_SETTLE_MAX_MS;
static const int lunar_state_mask_max = LUNAR_STATE_MASK_ALL;

/* provider_mask of one item; process context. */
static int lunar_state_mask_handler(const struct ctl_table *table, int write,
				    void *buf, size_t *lenp, loff_t *ppos)
{
	struct lunar_state_item *it = container_of(
		table->data, struct lunar_state_item, provider_mask);
	u32 topic = it - lunar_state_items;
	// checkpatch: allow CONST_STRUCT: a copy whose data points to a local.
	struct ctl_table tmp = *table;
	unsigned long flags;
	int val, old, ret;
	bool changed;

	val = READ_ONCE(it->provider_mask);
	tmp.data = &val;
	ret = proc_dointvec_minmax(&tmp, write, buf, lenp, ppos);
	if (ret || !write)
		return ret;

	spin_lock_irqsave(&it->lock, flags);
	old = it->provider_mask;
	WRITE_ONCE(it->provider_mask, val);
	changed = lunar_state_recompute(it, topic);
	spin_unlock_irqrestore(&it->lock, flags);
	if (old != val)
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_MASK_CHANGES);
	/* As a report: display keeps its settle_ms. */
	if (changed)
		lunar_state_queue(it, topic);
	return 0;
}

#define LUNAR_STATE_MASK_SYSCTL(topic)                           \
	{                                                        \
		.procname = "provider_mask",                     \
		.data = &lunar_state_items[topic].provider_mask, \
		.maxlen = sizeof(int), .mode = 0644,             \
		.proc_handler = lunar_state_mask_handler,        \
		.extra1 = SYSCTL_ZERO,                           \
		.extra2 = (void *)&lunar_state_mask_max,         \
	}

// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table lunar_state_display_sysctls[] = {
	{
		.procname = "settle_ms",
		.data = &lunar_state_settle_ms,
		.maxlen = sizeof(int),
		.mode = 0644,
		.proc_handler = proc_dointvec_minmax,
		.extra1 = SYSCTL_ZERO,
		.extra2 = (void *)&lunar_state_settle_max,
	},
	LUNAR_STATE_MASK_SYSCTL(LUNAR_STATE_DISPLAY),
};

/* The other items have only provider_mask, each in its own directory. */
// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table lunar_state_mask_sysctls[][1] = {
	{ LUNAR_STATE_MASK_SYSCTL(LUNAR_STATE_CHARGING) },
	{ LUNAR_STATE_MASK_SYSCTL(LUNAR_STATE_THERMAL) },
	{ LUNAR_STATE_MASK_SYSCTL(LUNAR_STATE_TOP_APP) },
	{ LUNAR_STATE_MASK_SYSCTL(LUNAR_STATE_CATEGORY) },
};

static const char *const lunar_state_mask_paths[] = {
	"lunar/core/state/charging",
	"lunar/core/state/thermal",
	"lunar/core/state/top_app",
	"lunar/core/state/category",
};

static_assert(ARRAY_SIZE(lunar_state_mask_paths) ==
	      ARRAY_SIZE(lunar_state_mask_sysctls));

/* The topics work before any feature's initcall can report. */
static int __init lunar_state_early_init(void)
{
	u32 i;

	for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
		struct lunar_state_item *it = &lunar_state_items[i];

		spin_lock_init(&it->lock);
		it->provider_mask = LUNAR_STATE_MASK_ALL;
		strscpy(it->source, "none", sizeof(it->source));
		seqcount_init(&it->seq);
		INIT_DELAYED_WORK(&it->work, lunar_state_work);
		srcu_init_notifier_head(&it->chain);
	}
	return 0;
}
core_initcall(lunar_state_early_init);

static int __init lunar_state_init(void)
{
	struct kobject *parent;
	u32 i;
	int ret;

	if (!register_sysctl("lunar/core/state/display",
			     lunar_state_display_sysctls))
		pr_warn("cannot register /proc/sys/lunar/core/state/display\n");
	for (i = 0; i < ARRAY_SIZE(lunar_state_mask_sysctls); i++)
		if (!register_sysctl(lunar_state_mask_paths[i],
				     lunar_state_mask_sysctls[i]))
			pr_warn("cannot register /proc/sys/%s\n",
				lunar_state_mask_paths[i]);

	lunar_state_dir = lunar_stats_dir_get("core", "state");
	if (!lunar_state_dir) {
		pr_warn("cannot create /sys/kernel/lunar/core/state\n");
	} else {
		ret = lunar_stats_file_add(lunar_state_dir, &lunar_state_stats);
		if (ret)
			pr_warn("cannot add the stats file: %d\n", ret);
		parent = lunar_stats_dir_kobj(lunar_state_dir);
		for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
			struct lunar_state_item *it = &lunar_state_items[i];
			struct kobject *kobj;

			kobj = kobject_create_and_add(it->name, parent);
			if (!kobj) {
				pr_warn("cannot create %s\n", it->name);
				continue;
			}
			/* The show functions find the item by its kobject. */
			WRITE_ONCE(it->kobj, kobj);
			if (sysfs_create_group(kobj, &lunar_state_group)) {
				pr_warn("cannot add the files of %s\n",
					it->name);
				WRITE_ONCE(it->kobj, NULL);
				kobject_put(kobj);
			}
		}
	}

	ret = lunar_state_supply_init();
	if (ret)
		pr_warn("no power_supply source of charging: %d\n", ret);
	return 0;
}
device_initcall(lunar_state_init);

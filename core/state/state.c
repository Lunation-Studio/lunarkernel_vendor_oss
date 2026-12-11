// SPDX-License-Identifier: GPL-2.0
/*
 * State center of the lunar core.
 *
 * Each topic keeps up to STATE_MAX_PROVIDERS providers. The raw value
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

#include "state_internal.h"

#define CREATE_TRACE_POINTS
#include "state_trace.h"

#define STATE_MAX_PROVIDERS 4
#define STATE_NAME_LEN 16
#define STATE_SETTLE_MAX_MS 10000
/* Provider classes: GENERIC, SOC, OEM, TEST (priority / 10, at most 3). */
#define STATE_NR_CLASSES 4
#define STATE_MASK_ALL (BIT(STATE_NR_CLASSES) - 1)

struct state_item {
	const char *name;
	/*
	 * Protects providers, nr, source and the writes of provider_mask; raw
	 * is written under it too.
	 */
	spinlock_t lock;
	struct lunar_state_provider *providers[STATE_MAX_PROVIDERS];
	unsigned int nr;
	/* The provider classes that take part; the sysctl data. */
	int provider_mask;
	/* Name of the provider that the raw value comes from, or "none". */
	char source[STATE_NAME_LEN];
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

static struct state_item state_items[LUNAR_STATE_NR_TOPICS] = {
	[LUNAR_STATE_DISPLAY] = { .name = "display" },
	[LUNAR_STATE_CHARGING] = { .name = "charging" },
	[LUNAR_STATE_THERMAL] = { .name = "thermal" },
	[LUNAR_STATE_TOP_APP] = { .name = "top_app" },
	[LUNAR_STATE_CATEGORY] = { .name = "category" },
	[LUNAR_STATE_POWER_MODE] = { .name = "power_mode" },
};

static int state_settle_ms = 500;

static const char *const state_stat_names[LUNAR_STATE_NR_STATS] = {
	"reports",	  "raw_changes",   "stable_changes",   "notify_runs",
	"settle_rearms",  "provider_adds", "provider_removes", "supply_events",
	"supply_queries", "supply_errors", "supply_ns",	       "supply_timed",
	"notify_ns",	  "notify_timed",  "supply_gone",      "settle_runs",
	"mask_changes",
};

static DEFINE_PER_CPU(u64[LUNAR_STATE_NR_STATS], state_stat_values);

struct lunar_stats_file lunar_state_stats = {
	.names = state_stat_names,
	.nr = LUNAR_STATE_NR_STATS,
	.values = (u64 __percpu *)&state_stat_values,
};

static struct lunar_stats_dir *state_dir;

static u32 state_now_ms(void)
{
	u32 ms = div_u64(ktime_get_boot_fast_ns(), NSEC_PER_MSEC);

	return ms ?: 1;
}

static struct state_item *state_item(enum lunar_state_topic topic)
{
	if ((unsigned int)topic >= LUNAR_STATE_NR_TOPICS)
		return NULL;
	return &state_items[topic];
}

static unsigned int state_class(const struct lunar_state_provider *p)
{
	return min_t(unsigned int, p->priority / 10, STATE_NR_CLASSES - 1);
}

static bool state_masked(const struct state_item *it,
			 const struct lunar_state_provider *p)
{
	return !(it->provider_mask & BIT(state_class(p)));
}

/* Recomputes the raw value; lock held. Returns whether it changed. */
static bool state_recompute(struct state_item *it, u32 topic)
{
	struct lunar_state_provider *best = NULL;
	u64 old = atomic64_read(&it->raw), raw;
	unsigned int i;

	for (i = 0; i < it->nr; i++) {
		struct lunar_state_provider *p = it->providers[i];

		if (p->value == LUNAR_STATE_UNKNOWN)
			continue;
		if (state_masked(it, p))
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

static void state_queue(struct state_item *it, u32 topic)
{
	unsigned long delay = 0;

	if (topic == LUNAR_STATE_DISPLAY)
		delay = msecs_to_jiffies(READ_ONCE(state_settle_ms));
	if (mod_delayed_work(system_unbound_wq, &it->work, delay) &&
	    topic == LUNAR_STATE_DISPLAY)
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_SETTLE_REARMS);
}

static void state_work(struct work_struct *work)
{
	struct state_item *it =
		container_of(to_delayed_work(work), struct state_item, work);
	u32 topic = it - state_items;
	char source[STATE_NAME_LEN];
	struct lunar_state_event ev;
	unsigned long flags;
	u64 raw, prev, start;
	u32 now;

	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_SETTLE_RUNS);
	raw = atomic64_read(&it->raw);
	prev = atomic64_read(&it->stable);
	if (raw == prev)
		return;

	now = state_now_ms();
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
	struct state_item *it = state_item(topic);

	return it ? atomic64_read(&it->stable) : LUNAR_STATE_UNKNOWN;
}

u64 lunar_state_get_raw(enum lunar_state_topic topic)
{
	struct state_item *it = state_item(topic);

	return it ? atomic64_read(&it->raw) : LUNAR_STATE_UNKNOWN;
}

u32 lunar_state_since_ms(enum lunar_state_topic topic)
{
	struct state_item *it = state_item(topic);

	return it ? READ_ONCE(it->since_ms) : 0;
}

bool lunar_state_top_app(struct lunar_state_top_app *out)
{
	struct state_item *it = &state_items[LUNAR_STATE_TOP_APP];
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
	struct state_item *it = state_item(topic);

	if (!it)
		return -EINVAL;
	return srcu_notifier_chain_register(&it->chain, nb);
}

int lunar_state_unregister(enum lunar_state_topic topic,
			   struct notifier_block *nb)
{
	struct state_item *it = state_item(topic);

	if (!it)
		return -EINVAL;
	/* Waits for running callbacks. */
	return srcu_notifier_chain_unregister(&it->chain, nb);
}

static bool state_name_ok(const char *name)
{
	size_t len, i;

	if (!name)
		return false;
	len = strnlen(name, STATE_NAME_LEN);
	if (!len || len >= STATE_NAME_LEN)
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
	struct state_item *it = state_item(topic);
	unsigned long flags;
	int ret = 0;

	if (!it || !state_name_ok(p->name))
		return -EINVAL;
	memset(p->name_copy, 0, sizeof(p->name_copy));
	strscpy(p->name_copy, p->name, sizeof(p->name_copy));
	p->topic = topic;
	p->reported = false;
	p->value = LUNAR_STATE_UNKNOWN;

	spin_lock_irqsave(&it->lock, flags);
	if (it->nr < STATE_MAX_PROVIDERS)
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
	struct state_item *it = state_item(p->topic);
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
		changed = state_recompute(it, p->topic);
	spin_unlock_irqrestore(&it->lock, flags);

	if (!found)
		return;
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_PROVIDER_REMOVES);
	if (changed)
		state_queue(it, p->topic);
}

void lunar_state_report(struct lunar_state_provider *p, u64 value)
{
	struct state_item *it = state_item(p->topic);
	unsigned long flags;
	bool changed;

	if (!it)
		return;
	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_REPORTS);
	spin_lock_irqsave(&it->lock, flags);
	p->value = value;
	p->reported = true;
	changed = state_recompute(it, p->topic);
	spin_unlock_irqrestore(&it->lock, flags);
	if (changed)
		state_queue(it, p->topic);
}

static const char *const state_display_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_DISPLAY_OFF] = "off",
	[LUNAR_DISPLAY_DOZE] = "doze",
	[LUNAR_DISPLAY_ON] = "on",
};

static const char *const state_charging_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_CHARGING_NONE] = "none",
	[LUNAR_CHARGING_WIRED] = "wired",
	[LUNAR_CHARGING_WIRELESS] = "wireless",
};

static const char *const state_category_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_CATEGORY_GAME] = "game",
	[LUNAR_CATEGORY_VIDEO] = "video",
	[LUNAR_CATEGORY_CAMERA] = "camera",
	[LUNAR_CATEGORY_NAVIGATION] = "navigation",
	[LUNAR_CATEGORY_OTHER] = "other",
};

static const char *const state_power_mode_names[] = {
	[LUNAR_STATE_UNKNOWN] = "unknown",
	[LUNAR_POWER_MODE_POWERSAVE] = "powersave",
	[LUNAR_POWER_MODE_BALANCE] = "balance",
	[LUNAR_POWER_MODE_PERFORMANCE] = "performance",
};

static const char *state_pick(const char *const *names, size_t nr, u64 value)
{
	return value < nr ? names[value] : "unknown";
}

static struct state_item *state_of_kobj(struct kobject *kobj, u32 *topic)
{
	u32 i;

	for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
		if (READ_ONCE(state_items[i].kobj) == kobj) {
			*topic = i;
			return &state_items[i];
		}
	}
	return NULL;
}

static ssize_t value_show(struct kobject *kobj, struct kobj_attribute *attr,
			  char *buf)
{
	struct state_item *it;
	struct lunar_state_top_app top;
	u32 topic;
	u64 v;

	it = state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	v = atomic64_read(&it->stable);

	switch (topic) {
	case LUNAR_STATE_DISPLAY:
		return sysfs_emit(buf, "%s\n",
				  state_pick(state_display_names,
					     ARRAY_SIZE(state_display_names),
					     v));
	case LUNAR_STATE_CHARGING:
		return sysfs_emit(buf, "%s %d\n",
				  state_pick(state_charging_names,
					     ARRAY_SIZE(state_charging_names),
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
	case LUNAR_STATE_CATEGORY:
		return sysfs_emit(buf, "%s\n",
				  state_pick(state_category_names,
					     ARRAY_SIZE(state_category_names),
					     v));
	case LUNAR_STATE_POWER_MODE:
		return sysfs_emit(buf, "%s\n",
				  state_pick(state_power_mode_names,
					     ARRAY_SIZE(state_power_mode_names),
					     v));
	default:
		return sysfs_emit(buf, "%llu\n", v);
	}
}

static ssize_t source_show(struct kobject *kobj, struct kobj_attribute *attr,
			   char *buf)
{
	char source[STATE_NAME_LEN];
	struct state_item *it;
	unsigned long flags;
	u32 topic;

	it = state_of_kobj(kobj, &topic);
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
	struct state_item *it;
	u32 topic;

	it = state_of_kobj(kobj, &topic);
	if (!it)
		return -ENODEV;
	return sysfs_emit(buf, "%lu\n", atomic_long_read(&it->transitions));
}

struct state_line {
	char name[STATE_NAME_LEN];
	u64 value;
	u8 priority;
	bool masked;
};

static ssize_t providers_show(struct kobject *kobj, struct kobj_attribute *attr,
			      char *buf)
{
	struct state_line lines[STATE_MAX_PROVIDERS];
	struct state_item *it;
	unsigned int nr, i;
	unsigned long flags;
	ssize_t len = 0;
	u32 topic;

	it = state_of_kobj(kobj, &topic);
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
		lines[i].masked = state_masked(it, p);
	}
	spin_unlock_irqrestore(&it->lock, flags);

	for (i = 0; i < nr; i++)
		len += sysfs_emit_at(buf, len, "%s %u %llu %d\n", lines[i].name,
				     lines[i].priority, lines[i].value,
				     lines[i].masked);
	return len;
}

static struct kobj_attribute state_value_attr =
	__ATTR(value, 0400, value_show, NULL);
static struct kobj_attribute state_source_attr =
	__ATTR(source, 0400, source_show, NULL);
static struct kobj_attribute state_transitions_attr =
	__ATTR(transitions, 0400, transitions_show, NULL);
static struct kobj_attribute state_providers_attr =
	__ATTR(providers, 0400, providers_show, NULL);

static struct attribute *state_attrs[] = {
	&state_value_attr.attr,
	&state_source_attr.attr,
	&state_transitions_attr.attr,
	&state_providers_attr.attr,
	NULL,
};

static const struct attribute_group state_group = {
	.attrs = state_attrs,
};

static const int state_settle_max = STATE_SETTLE_MAX_MS;
static const int state_mask_max = STATE_MASK_ALL;

/* provider_mask of one item; process context. */
static int state_mask_handler(const struct ctl_table *table, int write,
			      void *buf, size_t *lenp, loff_t *ppos)
{
	struct state_item *it =
		container_of(table->data, struct state_item, provider_mask);
	u32 topic = it - state_items;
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
	changed = state_recompute(it, topic);
	spin_unlock_irqrestore(&it->lock, flags);
	if (old != val)
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_MASK_CHANGES);
	/* As a report: display keeps its settle_ms. */
	if (changed)
		state_queue(it, topic);
	return 0;
}

#define STATE_MASK_SYSCTL(topic)                                           \
	{                                                                  \
		.procname = "provider_mask",                               \
		.data = &state_items[topic].provider_mask,                 \
		.maxlen = sizeof(int), .mode = 0644,                       \
		.proc_handler = state_mask_handler, .extra1 = SYSCTL_ZERO, \
		.extra2 = (void *)&state_mask_max,                         \
	}

// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table state_display_sysctls[] = {
	{
		.procname = "settle_ms",
		.data = &state_settle_ms,
		.maxlen = sizeof(int),
		.mode = 0644,
		.proc_handler = proc_dointvec_minmax,
		.extra1 = SYSCTL_ZERO,
		.extra2 = (void *)&state_settle_max,
	},
	STATE_MASK_SYSCTL(LUNAR_STATE_DISPLAY),
};

/* The other items have only provider_mask, each in its own directory. */
// checkpatch: allow CONST_STRUCT: register_sysctl() takes a writable table on 6.12.
static struct ctl_table state_mask_sysctls[][1] = {
	{ STATE_MASK_SYSCTL(LUNAR_STATE_CHARGING) },
	{ STATE_MASK_SYSCTL(LUNAR_STATE_THERMAL) },
	{ STATE_MASK_SYSCTL(LUNAR_STATE_TOP_APP) },
	{ STATE_MASK_SYSCTL(LUNAR_STATE_CATEGORY) },
	{ STATE_MASK_SYSCTL(LUNAR_STATE_POWER_MODE) },
};

static const char *const state_mask_paths[] = {
	"lunar/core/state/charging",   "lunar/core/state/thermal",
	"lunar/core/state/top_app",    "lunar/core/state/category",
	"lunar/core/state/power_mode",
};

static_assert(ARRAY_SIZE(state_mask_paths) == ARRAY_SIZE(state_mask_sysctls));
/* Every item but display, which has its own table. */
static_assert(ARRAY_SIZE(state_mask_sysctls) == LUNAR_STATE_NR_TOPICS - 1);

/* The topics work before any feature's initcall can report. */
static int __init state_early_init(void)
{
	u32 i;

	for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
		struct state_item *it = &state_items[i];

		spin_lock_init(&it->lock);
		it->provider_mask = STATE_MASK_ALL;
		strscpy(it->source, "none", sizeof(it->source));
		seqcount_init(&it->seq);
		INIT_DELAYED_WORK(&it->work, state_work);
		srcu_init_notifier_head(&it->chain);
	}
	return 0;
}
core_initcall(state_early_init);

static int __init state_init(void)
{
	struct kobject *parent;
	u32 i;
	int ret;

	if (!register_sysctl("lunar/core/state/display", state_display_sysctls))
		pr_warn("cannot register /proc/sys/lunar/core/state/display\n");
	for (i = 0; i < ARRAY_SIZE(state_mask_sysctls); i++)
		if (!register_sysctl(state_mask_paths[i],
				     state_mask_sysctls[i]))
			pr_warn("cannot register /proc/sys/%s\n",
				state_mask_paths[i]);

	state_dir = lunar_stats_dir_get("core", "state");
	if (!state_dir) {
		pr_warn("cannot create /sys/kernel/lunar/core/state\n");
	} else {
		ret = lunar_stats_file_add(state_dir, &lunar_state_stats);
		if (ret)
			pr_warn("cannot add the stats file: %d\n", ret);
		parent = lunar_stats_dir_kobj(state_dir);
		for (i = 0; i < LUNAR_STATE_NR_TOPICS; i++) {
			struct state_item *it = &state_items[i];
			struct kobject *kobj;

			kobj = kobject_create_and_add(it->name, parent);
			if (!kobj) {
				pr_warn("cannot create %s\n", it->name);
				continue;
			}
			/* The show functions find the item by its kobject. */
			WRITE_ONCE(it->kobj, kobj);
			if (sysfs_create_group(kobj, &state_group)) {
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
device_initcall(state_init);

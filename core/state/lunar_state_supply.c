// SPDX-License-Identifier: GPL-2.0
/*
 * Generic source of the charging topic: the power_supply notifier chain.
 *
 * Supplies are cached by name (at most LUNAR_SUPPLY_MAX), as wired, wireless
 * or battery; other types are only counted. Each event queries one property
 * of the notifying supply only: ONLINE for an external supply, STATUS for a
 * battery, and the battery only while an external supply is online. When
 * external power comes, every cached battery is queried once; when it goes,
 * the batteries are marked not charging without a query. Unplugged, which
 * is the usual state, battery events cost no query at all.
 *
 * power_supply_unregister() sends no event, so every event also looks up
 * the other external supplies marked online by name and drops those that
 * are gone; until the next event of any supply, charging keeps the value
 * of a removed online supply. A new supply that finds the cache full first
 * drops every cached supply that is gone, offline ones and batteries
 * included.
 */

#define pr_fmt(fmt) "lunar: state: " fmt

#include <linux/device.h>
#include <linux/mutex.h>
#include <linux/notifier.h>
#include <linux/power_supply.h>
#include <linux/string.h>
#include <linux/version.h>
#include <lunar/state.h>
#include <lunar/stats.h>

#include "lunar_state_internal.h"

#define LUNAR_SUPPLY_MAX 8
#define LUNAR_SUPPLY_NAME_LEN 32

enum lunar_supply_kind {
	LUNAR_SUPPLY_NONE,
	LUNAR_SUPPLY_WIRED,
	LUNAR_SUPPLY_WIRELESS,
	LUNAR_SUPPLY_BATTERY,
};

struct lunar_supply {
	char name[LUNAR_SUPPLY_NAME_LEN];
	enum lunar_supply_kind kind;
	/* Online for an external supply, charging for a battery. */
	bool on;
};

/* Protects the cache and lunar_supply_value; process context only. */
static DEFINE_MUTEX(lunar_supply_lock);
static struct lunar_supply lunar_supplies[LUNAR_SUPPLY_MAX];
static unsigned int lunar_supply_nr;
static u64 lunar_supply_value = LUNAR_STATE_UNKNOWN;

static struct lunar_state_provider lunar_supply_provider = {
	.name = "power_supply",
	.priority = LUNAR_STATE_PRIO_GENERIC,
};

static enum lunar_supply_kind lunar_supply_classify(enum power_supply_type type)
{
	switch (type) {
	case POWER_SUPPLY_TYPE_MAINS:
	case POWER_SUPPLY_TYPE_USB:
	case POWER_SUPPLY_TYPE_USB_DCP:
	case POWER_SUPPLY_TYPE_USB_CDP:
	case POWER_SUPPLY_TYPE_USB_ACA:
	case POWER_SUPPLY_TYPE_USB_TYPE_C:
	case POWER_SUPPLY_TYPE_USB_PD:
	case POWER_SUPPLY_TYPE_USB_PD_DRP:
	case POWER_SUPPLY_TYPE_APPLE_BRICK_ID:
		return LUNAR_SUPPLY_WIRED;
	case POWER_SUPPLY_TYPE_WIRELESS:
		return LUNAR_SUPPLY_WIRELESS;
	case POWER_SUPPLY_TYPE_BATTERY:
		return LUNAR_SUPPLY_BATTERY;
	default:
		return LUNAR_SUPPLY_NONE;
	}
}

static bool lunar_supply_query(struct power_supply *psy,
			       enum power_supply_property prop, int *out)
{
	union power_supply_propval val = {};
	int ret;

	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_SUPPLY_QUERIES);
	ret = power_supply_get_property(psy, prop, &val);
	if (ret) {
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_SUPPLY_ERRORS);
		return false;
	}
	*out = val.intval;
	return true;
}

static bool lunar_supply_external_online(void)
{
	unsigned int i;

	for (i = 0; i < lunar_supply_nr; i++)
		if (lunar_supplies[i].kind != LUNAR_SUPPLY_BATTERY &&
		    lunar_supplies[i].on)
			return true;
	return false;
}

static void lunar_supply_query_battery(struct power_supply *psy,
				       struct lunar_supply *s)
{
	int status;

	if (lunar_supply_query(psy, POWER_SUPPLY_PROP_STATUS, &status))
		s->on = status == POWER_SUPPLY_STATUS_CHARGING;
}

/* Queries every cached battery once, by name. */
static void lunar_supply_query_batteries(void)
{
	unsigned int i;

	for (i = 0; i < lunar_supply_nr; i++) {
		struct lunar_supply *s = &lunar_supplies[i];
		struct power_supply *psy;

		if (s->kind != LUNAR_SUPPLY_BATTERY)
			continue;
		psy = power_supply_get_by_name(s->name);
		if (!psy)
			continue;
		lunar_supply_query_battery(psy, s);
		power_supply_put(psy);
	}
}

/*
 * Drops the cached supplies other than self that are no longer registered:
 * only the external ones marked online, or, with all, any of them.
 */
static void lunar_supply_prune(const char *self, bool all)
{
	unsigned int i = 0;

	while (i < lunar_supply_nr) {
		struct lunar_supply *s = &lunar_supplies[i];
		struct power_supply *psy;

		if ((!all && (s->kind == LUNAR_SUPPLY_BATTERY || !s->on)) ||
		    !strcmp(s->name, self)) {
			i++;
			continue;
		}
		psy = power_supply_get_by_name(s->name);
		if (psy) {
			power_supply_put(psy);
			i++;
			continue;
		}
		lunar_stats_inc(&lunar_state_stats,
				LUNAR_STATE_STAT_SUPPLY_GONE);
		memmove(s, s + 1, (lunar_supply_nr - i - 1) * sizeof(*s));
		lunar_supply_nr--;
	}
}

static struct lunar_supply *lunar_supply_find(const char *name)
{
	unsigned int i;

	for (i = 0; i < lunar_supply_nr; i++)
		if (!strcmp(lunar_supplies[i].name, name))
			return &lunar_supplies[i];
	return NULL;
}

static void lunar_supply_publish(void)
{
	bool wired = false, wireless = false, charging = false;
	unsigned int i;
	u64 value;

	for (i = 0; i < lunar_supply_nr; i++) {
		struct lunar_supply *s = &lunar_supplies[i];

		if (!s->on)
			continue;
		if (s->kind == LUNAR_SUPPLY_WIRED)
			wired = true;
		else if (s->kind == LUNAR_SUPPLY_WIRELESS)
			wireless = true;
		else
			charging = true;
	}

	if (!lunar_supply_nr)
		value = LUNAR_STATE_UNKNOWN;
	else if (wireless)
		value = LUNAR_CHARGING_WIRELESS;
	else if (wired)
		value = LUNAR_CHARGING_WIRED;
	else
		value = LUNAR_CHARGING_NONE;
	if (value != LUNAR_CHARGING_NONE && value != LUNAR_STATE_UNKNOWN &&
	    charging)
		value |= LUNAR_CHARGING_ACTIVE;

	if (value == lunar_supply_value)
		return;
	lunar_supply_value = value;
	lunar_state_report(&lunar_supply_provider, value);
}

/* One event of psy; lunar_supply_lock held. */
static void lunar_supply_handle(struct power_supply *psy)
{
	enum lunar_supply_kind kind = lunar_supply_classify(psy->desc->type);
	const char *name = psy->desc->name;
	struct lunar_supply *s;
	bool was, now;
	int online;

	lunar_stats_inc(&lunar_state_stats, LUNAR_STATE_STAT_SUPPLY_EVENTS);
	if (kind == LUNAR_SUPPLY_NONE || !name)
		return;

	lunar_supply_prune(name, false);
	was = lunar_supply_external_online();

	s = lunar_supply_find(name);
	if (!s) {
		/* Supplies that come and go under new names fill the cache. */
		if (lunar_supply_nr == LUNAR_SUPPLY_MAX)
			lunar_supply_prune(name, true);
		if (lunar_supply_nr == LUNAR_SUPPLY_MAX ||
		    strlen(name) >= LUNAR_SUPPLY_NAME_LEN) {
			lunar_stats_inc(&lunar_state_stats,
					LUNAR_STATE_STAT_SUPPLY_ERRORS);
			lunar_supply_publish();
			return;
		}
		s = &lunar_supplies[lunar_supply_nr++];
		strscpy(s->name, name, sizeof(s->name));
		s->kind = kind;
		s->on = false;
	}

	if (s->kind == LUNAR_SUPPLY_BATTERY) {
		if (was)
			lunar_supply_query_battery(psy, s);
	} else {
		if (lunar_supply_query(psy, POWER_SUPPLY_PROP_ONLINE, &online))
			s->on = online != 0;
		now = lunar_supply_external_online();
		if (!was && now) {
			lunar_supply_query_batteries();
		} else if (was && !now) {
			unsigned int i;

			for (i = 0; i < lunar_supply_nr; i++)
				if (lunar_supplies[i].kind ==
				    LUNAR_SUPPLY_BATTERY)
					lunar_supplies[i].on = false;
		}
	}
	lunar_supply_publish();
}

static void lunar_supply_event(struct power_supply *psy)
{
	u64 start = lunar_stats_timed_start();

	mutex_lock(&lunar_supply_lock);
	lunar_supply_handle(psy);
	mutex_unlock(&lunar_supply_lock);
	lunar_stats_timed_end(&lunar_state_stats, LUNAR_STATE_STAT_SUPPLY_NS,
			      start);
}

/* Runs in power_supply_changed_work(), process context. */
static int lunar_supply_notify(struct notifier_block *nb, unsigned long event,
			       void *data)
{
	if (event != PSY_EVENT_PROP_CHANGED || !data)
		return NOTIFY_DONE;
	lunar_supply_event(data);
	return NOTIFY_OK;
}

static struct notifier_block lunar_supply_nb = {
	.notifier_call = lunar_supply_notify,
};

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
static int lunar_supply_seed(struct power_supply *psy, void *data)
{
#else
static int lunar_supply_seed(struct device *dev, void *data)
{
	struct power_supply *psy = dev_get_drvdata(dev);
#endif
	if (psy)
		lunar_supply_event(psy);
	return 0;
}

int lunar_state_supply_init(void)
{
	int ret;

	ret = lunar_state_provider_add(LUNAR_STATE_CHARGING,
				       &lunar_supply_provider);
	if (ret)
		return ret;
	ret = power_supply_reg_notifier(&lunar_supply_nb);
	if (ret) {
		lunar_state_provider_remove(&lunar_supply_provider);
		return ret;
	}
#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
	power_supply_for_each_psy(NULL, lunar_supply_seed);
#else
	power_supply_for_each_device(NULL, lunar_supply_seed);
#endif
	return 0;
}

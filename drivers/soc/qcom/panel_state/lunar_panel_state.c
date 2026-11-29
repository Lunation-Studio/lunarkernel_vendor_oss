// SPDX-License-Identifier: GPL-2.0-only
/*
 * Display state from the Qualcomm panel_event_notifier module: registers a
 * callback for the panels that the stock display driver adds and reports
 * on, doze and off to core/state as a SoC-priority display provider.
 *
 * The stock module exports its register and unregister functions with
 * EXPORT_SYMBOL, so they are bound through listed legacy late slots, which
 * pin the module. Panels are looked up in the device tree (nodes with
 * qcom,mdss-dsi-panel-name that a registered drm_panel belongs to). There
 * is no timer: the lookup runs once at init, when the provider module goes
 * live, and when a qcom,dsi-display device binds its driver, which is where
 * the stock driver adds its panels, or unbinds it.
 */

#define pr_fmt(fmt) "lunar_panel_state: " fmt

#include <drm/drm_panel.h>
#include <linux/device.h>
#include <linux/err.h>
#include <linux/init.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/moduleparam.h>
#include <linux/mutex.h>
#include <linux/notifier.h>
#include <linux/of.h>
#include <linux/of_platform.h>
#include <linux/percpu.h>
#include <linux/platform_device.h>
#include <linux/slab.h>
#include <linux/spinlock.h>
#include <linux/string.h>
#include <linux/workqueue.h>
#include <lunar/late_symbol.h>
#include <lunar/panel_state.h>
#include <lunar/panel_state_test.h>
#include <lunar/state.h>
#include <lunar/stats.h>

/* Must be a literal: it is also the name the legacy list binds. */
#define LUNAR_PANEL_STATE_PROVIDER "panel_event_notifier"
#define LUNAR_PANEL_STATE_DISPLAY "qcom,dsi-display"
#define LUNAR_PANEL_STATE_PANEL_NAME "qcom,mdss-dsi-panel-name"
#define LUNAR_PANEL_STATE_MAX_PANELS 4

enum lunar_panel_state_stat {
	LUNAR_PANEL_STATE_SCANS,
	LUNAR_PANEL_STATE_PROVIDER_WAITS,
	LUNAR_PANEL_STATE_PROVIDER_LIVE,
	LUNAR_PANEL_STATE_DISPLAY_BOUND,
	LUNAR_PANEL_STATE_PANEL_ABSENT,
	LUNAR_PANEL_STATE_PANEL_AMBIGUOUS,
	LUNAR_PANEL_STATE_REGISTER_OK,
	LUNAR_PANEL_STATE_REGISTER_BUSY,
	LUNAR_PANEL_STATE_REGISTER_ERRORS,
	LUNAR_PANEL_STATE_REREGISTERS,
	LUNAR_PANEL_STATE_PANEL_LOST,
	LUNAR_PANEL_STATE_EVENTS,
	LUNAR_PANEL_STATE_EARLY_IGNORED,
	LUNAR_PANEL_STATE_TYPE_IGNORED,
	LUNAR_PANEL_STATE_STALE_IGNORED,
	LUNAR_PANEL_STATE_REPORTS,
	LUNAR_PANEL_STATE_EVENT_NS,
	LUNAR_PANEL_STATE_EVENT_TIMED,
	LUNAR_PANEL_STATE_NR_STATS,
};

static const char *const lunar_panel_state_stat_names[] = {
	"scans",	   "provider_waits",  "provider_live", "display_bound",
	"panel_absent",	   "panel_ambiguous", "register_ok",   "register_busy",
	"register_errors", "reregisters",     "panel_lost",    "events",
	"early_ignored",   "type_ignored",    "stale_ignored", "reports",
	"event_ns",	   "event_timed",
};

static_assert(ARRAY_SIZE(lunar_panel_state_stat_names) ==
	      LUNAR_PANEL_STATE_NR_STATS);

static DEFINE_PER_CPU(u64[LUNAR_PANEL_STATE_NR_STATS],
		      lunar_panel_state_values);

static struct lunar_stats_file lunar_panel_state_stats = {
	.names = lunar_panel_state_stat_names,
	.nr = LUNAR_PANEL_STATE_NR_STATS,
	.values = (u64 __percpu *)&lunar_panel_state_values,
};

static unsigned int primary_client = 7;
module_param(primary_client, uint, 0);
MODULE_PARM_DESC(primary_client, "Client slot of the primary panel, 0 to 8");

static char *primary_panel;
module_param(primary_panel, charp, 0);
MODULE_PARM_DESC(primary_panel,
		 "DT node name of the primary panel; empty: the only one");

static int secondary_client = -1;
module_param(secondary_client, int, 0);
MODULE_PARM_DESC(secondary_client,
		 "Client slot of the secondary panel, 0 to 8; -1: off");

static char *secondary_panel;
module_param(secondary_panel, charp, 0);
MODULE_PARM_DESC(secondary_panel, "DT node name of the secondary panel");

struct lunar_panel_state_slot {
	/* Written under scan_mutex and value_lock; compared, never dereferenced. */
	struct drm_panel *panel;
	/* The register result; NULL while not registered. */
	void *cookie;
	/* The DT node of panel while registered, with a reference. */
	struct device_node *np;
	/* 0 to 8, or -1: not wanted. */
	int client;
	enum panel_event_notifier_tag tag;
	/* The wanted DT node name, a boot parameter or want_copy; NULL: none. */
	const char *want;
	/* The test hook's copy of the name, freed when replaced. */
	char *want_copy;
	/* LUNAR_DISPLAY_* or unknown, under value_lock. */
	u8 value;
	/* Register refused; not retried. */
	bool failed;
};

static struct lunar_panel_state_slot lunar_panel_state_slots[] = {
	{ .tag = PANEL_EVENT_NOTIFICATION_PRIMARY, .client = -1 },
	{ .tag = PANEL_EVENT_NOTIFICATION_SECONDARY, .client = -1 },
};

#define lunar_panel_state_primary (&lunar_panel_state_slots[0])
#define lunar_panel_state_secondary (&lunar_panel_state_slots[1])

/* checkpatch: allow SPACING, NEW_TYPEDEFS: the stock prototypes, cast to at the call */
typedef typeof(&panel_event_notifier_register) lunar_panel_state_reg_fn;
/* checkpatch: allow SPACING, NEW_TYPEDEFS: the stock prototypes, cast to at the call */
typedef typeof(&panel_event_notifier_unregister) lunar_panel_state_unreg_fn;

/* A registered panel of the DT; the scan holds a reference to np. */
struct lunar_panel_state_found {
	struct device_node *np;
	struct drm_panel *panel;
};

static LUNAR_LATE_SYMBOL_LEGACY(lunar_panel_state_register,
				panel_event_notifier_register,
				LUNAR_PANEL_STATE_PROVIDER);
static LUNAR_LATE_SYMBOL_LEGACY(lunar_panel_state_unregister,
				panel_event_notifier_unregister,
				LUNAR_PANEL_STATE_PROVIDER);

static struct lunar_state_provider lunar_panel_state_provider = {
	.name = "qcom_panel",
	.priority = LUNAR_STATE_PRIO_SOC,
};

/* Serializes the scans, the slots' registrations and the test hook. */
static DEFINE_MUTEX(lunar_panel_state_scan_mutex);
/* The slots' values and the last reported value; process context only. */
static DEFINE_SPINLOCK(lunar_panel_state_value_lock);
static u8 lunar_panel_state_reported;
static bool lunar_panel_state_live_registered;
static bool lunar_panel_state_ambiguity_told;

static void lunar_panel_state_inc(enum lunar_panel_state_stat stat)
{
	lunar_stats_inc(&lunar_panel_state_stats, stat);
}

/* Reports the highest value of the slots when it changed. */
static void lunar_panel_state_publish_locked(void)
{
	u8 value = LUNAR_STATE_UNKNOWN;
	unsigned int i;

	lockdep_assert_held(&lunar_panel_state_value_lock);
	for (i = 0; i < ARRAY_SIZE(lunar_panel_state_slots); i++)
		value = max(value, lunar_panel_state_slots[i].value);
	if (value == lunar_panel_state_reported)
		return;
	lunar_panel_state_reported = value;
	/* Under the lock, so reports keep the order of the values. */
	lunar_state_report(&lunar_panel_state_provider, value);
	lunar_panel_state_inc(LUNAR_PANEL_STATE_REPORTS);
}

/*
 * Sets the value of an event for panel, unless the slot no longer has that
 * panel; false: a late call. Checked under the lock that a lost panel is
 * cleared under, so no value outlives the registration.
 */
static bool lunar_panel_state_set_value(struct lunar_panel_state_slot *slot,
					struct drm_panel *panel, u8 value)
{
	bool current_panel;

	spin_lock(&lunar_panel_state_value_lock);
	current_panel = slot->panel == panel;
	if (current_panel) {
		slot->value = value;
		lunar_panel_state_publish_locked();
	}
	spin_unlock(&lunar_panel_state_value_lock);
	return current_panel;
}

/* Points the slot at panel; forget: its value goes back to unknown. */
static void lunar_panel_state_point(struct lunar_panel_state_slot *slot,
				    struct drm_panel *panel, bool forget)
{
	spin_lock(&lunar_panel_state_value_lock);
	WRITE_ONCE(slot->panel, panel);
	if (forget) {
		slot->value = LUNAR_STATE_UNKNOWN;
		lunar_panel_state_publish_locked();
	}
	spin_unlock(&lunar_panel_state_value_lock);
}

/*
 * Called by the provider's trigger in process context, possibly with DRM
 * locks held: no sleeping, no allocation, no mutex.
 */
static void
lunar_panel_state_event(enum panel_event_notifier_tag tag,
			struct panel_event_notification *notification,
			void *pvt_data)
{
	struct lunar_panel_state_slot *slot = pvt_data;
	u64 start = lunar_stats_timed_start();
	u8 value;

	lunar_panel_state_inc(LUNAR_PANEL_STATE_EVENTS);
	if (notification->notif_data.early_trigger) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_EARLY_IGNORED);
		goto out;
	}
	/*
	 * A late call of a registration for a panel that has been replaced or
	 * lost; checked again under the lock below.
	 */
	if (notification->panel != READ_ONCE(slot->panel)) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_STALE_IGNORED);
		goto out;
	}
	switch (notification->notif_type) {
	case DRM_PANEL_EVENT_BLANK:
		value = LUNAR_DISPLAY_OFF;
		break;
	case DRM_PANEL_EVENT_UNBLANK:
		value = LUNAR_DISPLAY_ON;
		break;
	case DRM_PANEL_EVENT_BLANK_LP:
		value = LUNAR_DISPLAY_DOZE;
		break;
	default:
		lunar_panel_state_inc(LUNAR_PANEL_STATE_TYPE_IGNORED);
		goto out;
	}
	if (!lunar_panel_state_set_value(slot, notification->panel, value))
		lunar_panel_state_inc(LUNAR_PANEL_STATE_STALE_IGNORED);
out:
	lunar_stats_timed_end(&lunar_panel_state_stats,
			      LUNAR_PANEL_STATE_EVENT_NS, start);
}

static_assert(__same_type(&lunar_panel_state_event,
			  panel_event_notifier_handler));

/* The registered panels of the DT, at most LUNAR_PANEL_STATE_MAX_PANELS. */
static int lunar_panel_state_collect(struct lunar_panel_state_found *found)
{
	struct device_node *np;
	int n = 0;

	for_each_node_with_property(np, LUNAR_PANEL_STATE_PANEL_NAME) {
		struct drm_panel *panel = of_drm_find_panel(np);

		if (IS_ERR(panel)) {
			lunar_panel_state_inc(LUNAR_PANEL_STATE_PANEL_ABSENT);
			continue;
		}
		if (n == LUNAR_PANEL_STATE_MAX_PANELS) {
			of_node_put(np);
			break;
		}
		found[n].np = of_node_get(np);
		found[n].panel = panel;
		n++;
	}
	return n;
}

static void lunar_panel_state_release(struct lunar_panel_state_found *found,
				      int n)
{
	while (n--)
		of_node_put(found[n].np);
}

/* The node's name with @unit, as the boot parameters give it. */
static const char *lunar_panel_state_name(const struct device_node *np)
{
	return kbasename(np->full_name);
}

static const struct lunar_panel_state_found *
lunar_panel_state_find_name(const struct lunar_panel_state_found *found, int n,
			    const char *name)
{
	int i;

	for (i = 0; i < n; i++)
		if (!strcmp(lunar_panel_state_name(found[i].np), name))
			return &found[i];
	return NULL;
}

static const struct lunar_panel_state_found *
lunar_panel_state_find_node(const struct lunar_panel_state_found *found, int n,
			    const struct device_node *np)
{
	int i;

	for (i = 0; i < n; i++)
		if (found[i].np == np)
			return &found[i];
	return NULL;
}

/*
 * Whether every available qcom,dsi-display node has a device with a bound
 * driver. Each display device adds its own panels when it binds.
 */
static bool lunar_panel_state_displays_bound(void)
{
	struct device_node *np;

	for_each_compatible_node(np, NULL, LUNAR_PANEL_STATE_DISPLAY) {
		struct platform_device *pdev;
		bool bound;

		if (!of_device_is_available(np))
			continue;
		pdev = of_find_device_by_node(np);
		bound = pdev && device_is_bound(&pdev->dev);
		if (pdev)
			put_device(&pdev->dev);
		if (!bound) {
			of_node_put(np);
			return false;
		}
	}
	return true;
}

/* The panel a slot that is not registered should take, or NULL. */
static const struct lunar_panel_state_found *
lunar_panel_state_choose(struct lunar_panel_state_slot *slot,
			 const struct lunar_panel_state_found *found, int n)
{
	const struct lunar_panel_state_slot *secondary =
		lunar_panel_state_secondary;
	const struct lunar_panel_state_found *pick = NULL;
	int i, candidates = 0;

	if (slot->want)
		return lunar_panel_state_find_name(found, n, slot->want);
	/* Only the primary slot may go without a name. */
	if (slot != lunar_panel_state_primary)
		return NULL;
	/* While a display has not bound, the only panel may be the secondary. */
	if (!lunar_panel_state_displays_bound()) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_PROVIDER_WAITS);
		return NULL;
	}
	for (i = 0; i < n; i++) {
		if (secondary->client >= 0 && secondary->want &&
		    !strcmp(lunar_panel_state_name(found[i].np),
			    secondary->want))
			continue;
		pick = &found[i];
		candidates++;
	}
	if (candidates <= 1)
		return pick;
	lunar_panel_state_inc(LUNAR_PANEL_STATE_PANEL_AMBIGUOUS);
	if (!lunar_panel_state_ambiguity_told) {
		lunar_panel_state_ambiguity_told = true;
		pr_info("found %d panels, set lunar_panel_state.primary_panel\n",
			candidates);
	}
	return NULL;
}

/* again: a new registration for a replaced panel, counted in reregisters. */
static void
lunar_panel_state_register_slot(struct lunar_panel_state_slot *slot,
				const struct lunar_panel_state_found *pick,
				lunar_panel_state_reg_fn reg, bool again)
{
	void *cookie;

	/* Before registering, so the first event already matches. */
	lunar_panel_state_point(slot, pick->panel, false);
	cookie = reg(slot->tag, (enum panel_event_notifier_client)slot->client,
		     pick->panel, lunar_panel_state_event, slot);
	if (!IS_ERR_OR_NULL(cookie)) {
		slot->cookie = cookie;
		slot->np = of_node_get(pick->np);
		if (!again)
			lunar_panel_state_inc(LUNAR_PANEL_STATE_REGISTER_OK);
		return;
	}
	/* A taken client stays taken: its owner does not give it up. */
	if (PTR_ERR(cookie) == -EEXIST) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_REGISTER_BUSY);
		pr_warn("client %d is taken\n", slot->client);
	} else {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_REGISTER_ERRORS);
		pr_warn("registering client %d for panel %s failed: %ld\n",
			slot->client, lunar_panel_state_name(pick->np),
			PTR_ERR(cookie));
	}
	slot->failed = true;
	slot->cookie = NULL;
	lunar_panel_state_point(slot, NULL, true);
}

static void
lunar_panel_state_scan_slot(struct lunar_panel_state_slot *slot,
			    const struct lunar_panel_state_found *found, int n,
			    lunar_panel_state_reg_fn reg,
			    lunar_panel_state_unreg_fn unreg)
{
	const struct lunar_panel_state_found *now;

	if (slot->client < 0 || slot->failed)
		return;
	if (!slot->cookie) {
		now = lunar_panel_state_choose(slot, found, n);
		if (now)
			lunar_panel_state_register_slot(slot, now, reg, false);
		return;
	}
	now = lunar_panel_state_find_node(found, n, slot->np);
	if (now && now->panel == slot->panel)
		return;
	/* The display driver replaced or removed the panel object. */
	unreg(slot->cookie);
	slot->cookie = NULL;
	of_node_put(slot->np);
	slot->np = NULL;
	if (now) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_REREGISTERS);
		lunar_panel_state_register_slot(slot, now, reg, true);
		return;
	}
	lunar_panel_state_inc(LUNAR_PANEL_STATE_PANEL_LOST);
	lunar_panel_state_point(slot, NULL, true);
}

static struct notifier_block lunar_panel_state_live_nb;

static void lunar_panel_state_scan_fn(struct work_struct *work)
{
	struct lunar_panel_state_found found[LUNAR_PANEL_STATE_MAX_PANELS];
	lunar_panel_state_reg_fn reg;
	lunar_panel_state_unreg_fn unreg;
	unsigned int i;
	int n;

	mutex_lock(&lunar_panel_state_scan_mutex);
	reg = lunar_late_symbol_get_pinned(&lunar_panel_state_register);
	unreg = lunar_late_symbol_get_pinned(&lunar_panel_state_unregister);
	if (!reg || !unreg) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_PROVIDER_WAITS);
		goto out;
	}
	lunar_panel_state_inc(LUNAR_PANEL_STATE_SCANS);
	/* Both are pinned: the provider cannot go live again. */
	if (lunar_panel_state_live_registered) {
		unregister_module_notifier(&lunar_panel_state_live_nb);
		lunar_panel_state_live_registered = false;
	}
	n = lunar_panel_state_collect(found);
	for (i = 0; i < ARRAY_SIZE(lunar_panel_state_slots); i++)
		lunar_panel_state_scan_slot(&lunar_panel_state_slots[i], found,
					    n, reg, unreg);
	lunar_panel_state_release(found, n);
out:
	mutex_unlock(&lunar_panel_state_scan_mutex);
}

static DECLARE_WORK(lunar_panel_state_scan, lunar_panel_state_scan_fn);

static int lunar_panel_state_live(struct notifier_block *nb,
				  unsigned long action, void *data)
{
	struct module *mod = data;

	if (action == MODULE_STATE_LIVE &&
	    !strcmp(module_name(mod), LUNAR_PANEL_STATE_PROVIDER)) {
		lunar_panel_state_inc(LUNAR_PANEL_STATE_PROVIDER_LIVE);
		queue_work(system_unbound_wq, &lunar_panel_state_scan);
	}
	return NOTIFY_DONE;
}

/* After the slots' own blocks, which look the provider up first. */
static struct notifier_block lunar_panel_state_live_nb = {
	.notifier_call = lunar_panel_state_live,
	.priority = -1,
};

static int lunar_panel_state_bound(struct notifier_block *nb,
				   unsigned long action, void *data)
{
	struct device *dev = data;

	if (action != BUS_NOTIFY_BOUND_DRIVER &&
	    action != BUS_NOTIFY_UNBOUND_DRIVER)
		return NOTIFY_DONE;
	if (!dev->of_node ||
	    !of_device_is_compatible(dev->of_node, LUNAR_PANEL_STATE_DISPLAY))
		return NOTIFY_DONE;
	if (action == BUS_NOTIFY_BOUND_DRIVER)
		lunar_panel_state_inc(LUNAR_PANEL_STATE_DISPLAY_BOUND);
	/* An unbound display may have removed its panels. */
	queue_work(system_unbound_wq, &lunar_panel_state_scan);
	return NOTIFY_DONE;
}

static struct notifier_block lunar_panel_state_bound_nb = {
	.notifier_call = lunar_panel_state_bound,
};

static bool lunar_panel_state_valid_client(long client)
{
	return client >= 0 && client < PANEL_EVENT_NOTIFIER_CLIENT_MAX;
}

/*
 * Sets what a slot wants, with copy the test hook's copy of name or NULL;
 * scan_mutex held or before the first scan. An empty name is none.
 */
static void lunar_panel_state_want(struct lunar_panel_state_slot *slot,
				   int client, const char *name, char *copy)
{
	kfree(slot->want_copy);
	slot->want_copy = copy;
	slot->client = client;
	slot->failed = false;
	slot->want = name && name[0] ? name : NULL;
}

static void lunar_panel_state_parse_params(void)
{
	bool secondary = secondary_client != -1;

	if (lunar_panel_state_valid_client(primary_client))
		lunar_panel_state_want(lunar_panel_state_primary,
				       primary_client, primary_panel, NULL);
	else
		pr_warn("primary_client %u is not 0 to 8; primary panel off\n",
			primary_client);
	if (secondary && !lunar_panel_state_valid_client(secondary_client)) {
		pr_warn("secondary_client %d is not -1 or 0 to 8; secondary panel off\n",
			secondary_client);
	} else if (secondary && secondary_client == primary_client) {
		pr_warn("secondary_client %d is the primary client; secondary panel off\n",
			secondary_client);
	} else if (secondary && (!secondary_panel || !secondary_panel[0])) {
		pr_warn("secondary_client %d needs secondary_panel; secondary panel off\n",
			secondary_client);
	} else if (secondary) {
		lunar_panel_state_want(lunar_panel_state_secondary,
				       secondary_client, secondary_panel, NULL);
	}
	pr_info("primary_client %d primary_panel %s secondary_client %d secondary_panel %s\n",
		lunar_panel_state_primary->client,
		lunar_panel_state_primary->want ?: "auto",
		lunar_panel_state_secondary->client,
		lunar_panel_state_secondary->client < 0 ?
			"off" :
			lunar_panel_state_secondary->want);
}

#if IS_ENABLED(CONFIG_LUNAR_QCOM_PANEL_STATE_TEST_HOOKS)
void lunar_panel_state_test_configure(int primary_client,
				      const char *primary_panel,
				      int secondary_client,
				      const char *secondary_panel)
{
	struct lunar_panel_state_slot *slot = lunar_panel_state_slots;
	const int clients[] = { primary_client, secondary_client };
	const char *const names[] = { primary_panel, secondary_panel };
	unsigned int i;

	mutex_lock(&lunar_panel_state_scan_mutex);
	for (i = 0; i < ARRAY_SIZE(lunar_panel_state_slots); i++) {
		int client = lunar_panel_state_valid_client(clients[i]) ?
				     clients[i] :
				     -1;
		char *copy = NULL;

		if (slot[i].cookie)
			continue;
		/* A copy, never cut short: the caller's name may be on its stack. */
		if (names[i]) {
			copy = kstrdup(names[i], GFP_KERNEL);
			/* The allocator already warned. */
			if (!copy)
				client = -1;
		}
		lunar_panel_state_want(&slot[i], client, copy, copy);
	}
	mutex_unlock(&lunar_panel_state_scan_mutex);
	queue_work(system_unbound_wq, &lunar_panel_state_scan);
}
#endif

static int __init lunar_panel_state_init(void)
{
	struct lunar_stats_dir *dir;
	int ret;

	lunar_panel_state_parse_params();
	ret = lunar_state_provider_add(LUNAR_STATE_DISPLAY,
				       &lunar_panel_state_provider);
	if (ret) {
		pr_err("cannot add the display provider: %d\n", ret);
		return 0;
	}
	dir = lunar_stats_dir_get("display", "panel_state");
	if (!dir) {
		pr_err("cannot create the stats directory\n");
		return 0;
	}
	ret = lunar_stats_file_add(dir, &lunar_panel_state_stats);
	if (ret) {
		pr_err("cannot add the stats file: %d\n", ret);
		return 0;
	}
	/* A started legacy slot cannot be stopped; a failure leaves it idle. */
	ret = lunar_late_symbol_start(&lunar_panel_state_register);
	if (!ret)
		ret = lunar_late_symbol_start(&lunar_panel_state_unregister);
	if (ret) {
		pr_err("cannot watch for %s: %d\n", LUNAR_PANEL_STATE_PROVIDER,
		       ret);
		return 0;
	}
	/* The flag is the scan's to clear once the provider is pinned. */
	mutex_lock(&lunar_panel_state_scan_mutex);
	ret = register_module_notifier(&lunar_panel_state_live_nb);
	lunar_panel_state_live_registered = !ret;
	mutex_unlock(&lunar_panel_state_scan_mutex);
	if (ret) {
		pr_err("cannot watch modules: %d\n", ret);
		return 0;
	}
	ret = bus_register_notifier(&platform_bus_type,
				    &lunar_panel_state_bound_nb);
	if (ret) {
		pr_err("cannot watch the platform bus: %d\n", ret);
		mutex_lock(&lunar_panel_state_scan_mutex);
		if (lunar_panel_state_live_registered)
			unregister_module_notifier(&lunar_panel_state_live_nb);
		lunar_panel_state_live_registered = false;
		mutex_unlock(&lunar_panel_state_scan_mutex);
		return 0;
	}
	queue_work(system_unbound_wq, &lunar_panel_state_scan);
	return 0;
}
late_initcall(lunar_panel_state_init);

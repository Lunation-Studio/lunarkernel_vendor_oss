// SPDX-License-Identifier: GPL-2.0-only
/*
 * Test fixture of the Qualcomm panel state source in QEMU.
 *
 * The QEMU device tree has no display: dt_setup picks the first three
 * children of the root without a compatible (D, P1, P2), adds
 * compatible = "qcom,dsi-display" to D and qcom,mdss-dsi-panel-name to P1
 * and P2 (static properties, never freed), creates a platform device for
 * each and binds the one of D to a driver of this file by name, so the
 * driver core sends BUS_NOTIFY_BOUND_DRIVER for a qcom,dsi-display device.
 * Each panel node has two static drm_panel objects; panel_swap replaces the
 * registered one with the other, which changes the address.
 *
 * Real panel node names are longer than these; the kernel has no
 * OF_DYNAMIC, so no node can be added, and "rename <1|2> long" gives a
 * panel node a long name until "rename <1|2> orig". Nothing else looks the
 * chosen nodes up by name while the client runs.
 *
 * /proc/lunar_panel_state_test takes dt_setup, panel_add <1|2>,
 * panel_remove <1|2>, panel_swap <1|2>, rename, unbind, bind, rebind (the
 * display device), "clients <p> <s> <P|-> <S|->" (the test hook of the
 * source), "legacy <name>" (lunar_symbol_get_legacy) and "plain <name>"
 * (__symbol_get). A name that resolves is released again; the module
 * refcount is read while held and after the release.
 */

#define pr_fmt(fmt) "lunar_panel_state_test: " fmt

#include <drm/drm_connector.h>
#include <drm/drm_panel.h>
#include <linux/device.h>
#include <linux/err.h>
#include <linux/init.h>
#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/proc_fs.h>
#include <linux/seq_file.h>
#include <linux/string.h>
#include <linux/uaccess.h>
#include <lunar/panel_state_test.h>
#include <lunar/symbol_get.h>
#include <lunar/test_panel_notifier.h>

#define LUNAR_PANEL_STATE_TEST_PROC "lunar_panel_state_test"
#define LUNAR_PANEL_STATE_TEST_NAME_LEN 64

LUNAR_SYMBOL_GET_ALLOW(of_drm_find_panel, "lunar_test_no_such_module");
LUNAR_SYMBOL_GET_ALLOW(lunar_test_panel_wrong_owner,
		       "lunar_test_no_such_module");
LUNAR_SYMBOL_GET_ALLOW(lunar_test_panel_proprietary,
		       "lunar_test_panel_proprietary");
LUNAR_SYMBOL_GET_ALLOW(lunar_test_panel_gpl_listed, "panel_event_notifier");

/* As long as the longest panel node names of stock device trees, and more. */
static const char lunar_panel_state_test_long_name[] =
	"qcom,mdss_dsi_lunar_test_panel_with_a_long_name_cmd";

/* Static and never freed; the DT only reads the values. */
#define LUNAR_PANEL_STATE_TEST_PROP(prop, text)                              \
	{                                                                    \
		.name = prop, .length = sizeof(text), .value = (void *)text, \
	}

static struct property lunar_panel_state_test_props[] = {
	LUNAR_PANEL_STATE_TEST_PROP("compatible", "qcom,dsi-display"),
	LUNAR_PANEL_STATE_TEST_PROP("qcom,mdss-dsi-panel-name",
				    "lunar test panel 1"),
	LUNAR_PANEL_STATE_TEST_PROP("qcom,mdss-dsi-panel-name",
				    "lunar test panel 2"),
};

/* Index 0 is D, 1 and 2 are P1 and P2. */
static struct device_node *lunar_panel_state_test_nodes[3];
static struct platform_device *lunar_panel_state_test_pdevs[3];

/* Two objects per panel node; current[] says which one is registered. */
static struct drm_panel lunar_panel_state_test_panels[3][2];
static int lunar_panel_state_test_current[3] = { -1, -1, -1 };
/* The name of a renamed panel node; NULL: not renamed. */
static const char *lunar_panel_state_test_orig_name[3];

static const struct drm_panel_funcs lunar_panel_state_test_panel_funcs;

struct lunar_panel_state_test_lookup {
	unsigned long calls;
	int last;
	int held;
	int after;
};

static struct lunar_panel_state_test_lookup lunar_panel_state_test_legacy;
static struct lunar_panel_state_test_lookup lunar_panel_state_test_plain;

/* Serializes the commands. */
static DEFINE_MUTEX(lunar_panel_state_test_lock);

static int lunar_panel_state_test_probe(struct platform_device *pdev)
{
	return 0;
}

static struct platform_driver lunar_panel_state_test_driver = {
	.probe = lunar_panel_state_test_probe,
	.driver = {
		.name = "lunar_test_dsi",
	},
};

static bool lunar_panel_state_test_skip(struct device_node *np)
{
	return of_property_present(np, "compatible") ||
	       of_node_name_eq(np, "aliases") ||
	       of_node_name_eq(np, "__symbols__");
}

static int lunar_panel_state_test_dt_setup(void)
{
	static const char *const names[] = { "lunar_test_dsi",
					     "lunar_test_panel",
					     "lunar_test_panel" };
	struct device_node *np;
	unsigned int i, n = 0;
	int ret;

	if (lunar_panel_state_test_nodes[0])
		return -EBUSY;
	for_each_child_of_node(of_root, np) {
		if (lunar_panel_state_test_skip(np))
			continue;
		/* The reference is kept: the nodes stay in use. */
		lunar_panel_state_test_nodes[n++] = of_node_get(np);
		if (n == ARRAY_SIZE(lunar_panel_state_test_nodes)) {
			of_node_put(np);
			break;
		}
	}
	if (n < ARRAY_SIZE(lunar_panel_state_test_nodes)) {
		pr_err("found %u root nodes without compatible, need 3\n", n);
		return -ENODEV;
	}
	for (i = 0; i < ARRAY_SIZE(lunar_panel_state_test_nodes); i++) {
		ret = of_add_property(lunar_panel_state_test_nodes[i],
				      &lunar_panel_state_test_props[i]);
		if (ret)
			return ret;
	}
	ret = platform_driver_register(&lunar_panel_state_test_driver);
	if (ret)
		return ret;
	for (i = 0; i < ARRAY_SIZE(lunar_panel_state_test_pdevs); i++) {
		struct platform_device *pdev;

		pdev = platform_device_alloc(names[i],
					     i ? i : PLATFORM_DEVID_NONE);
		if (!pdev)
			return -ENOMEM;
		/* platform_device_release() puts the node again. */
		device_set_node(&pdev->dev,
				of_fwnode_handle(of_node_get(
					lunar_panel_state_test_nodes[i])));
		ret = platform_device_add(pdev);
		if (ret) {
			platform_device_put(pdev);
			return ret;
		}
		lunar_panel_state_test_pdevs[i] = pdev;
	}
	if (!device_is_bound(&lunar_panel_state_test_pdevs[0]->dev))
		pr_warn("the display device did not bind\n");
	return 0;
}

static int lunar_panel_state_test_panel(int index, bool add, bool swap)
{
	int *current_panel;
	struct drm_panel *panel;

	if (index < 1 || index > 2 || !lunar_panel_state_test_pdevs[index])
		return -EINVAL;
	current_panel = &lunar_panel_state_test_current[index];
	if (add && *current_panel >= 0)
		return -EBUSY;
	if (!add && *current_panel < 0)
		return -ENOENT;
	if (!add) {
		drm_panel_remove(
			&lunar_panel_state_test_panels[index][*current_panel]);
		if (!swap) {
			*current_panel = -1;
			return 0;
		}
	}
	*current_panel = *current_panel < 0 ? 0 : !*current_panel;
	panel = &lunar_panel_state_test_panels[index][*current_panel];
	drm_panel_init(panel, &lunar_panel_state_test_pdevs[index]->dev,
		       &lunar_panel_state_test_panel_funcs,
		       DRM_MODE_CONNECTOR_DSI);
	drm_panel_add(panel);
	return 0;
}

static int lunar_panel_state_test_rename(int index, const char *to)
{
	struct device_node *np;
	const char **orig;

	if (index < 1 || index > 2 || !lunar_panel_state_test_nodes[index])
		return -EINVAL;
	np = lunar_panel_state_test_nodes[index];
	orig = &lunar_panel_state_test_orig_name[index];
	if (!strcmp(to, "long") && !*orig) {
		*orig = np->full_name;
		WRITE_ONCE(np->full_name, lunar_panel_state_test_long_name);
		return 0;
	}
	if (!strcmp(to, "orig") && *orig) {
		WRITE_ONCE(np->full_name, *orig);
		*orig = NULL;
		return 0;
	}
	return -EINVAL;
}

/* Unbinds the display device, binds it, or both. */
static int lunar_panel_state_test_bind(bool unbind, bool bind)
{
	struct device *dev;
	int ret;

	if (!lunar_panel_state_test_pdevs[0])
		return -ENODEV;
	dev = &lunar_panel_state_test_pdevs[0]->dev;
	if (unbind)
		device_release_driver(dev);
	if (!bind)
		return 0;
	ret = device_attach(dev);
	if (ret < 0)
		return ret;
	return ret ? 0 : -ENODEV;
}

static const char *lunar_panel_state_test_name(const char *name)
{
	return strcmp(name, "-") ? name : NULL;
}

static void
lunar_panel_state_test_lookup(struct lunar_panel_state_test_lookup *l,
			      const char *name, bool legacy)
{
	struct module *owner;
	void *addr;

	addr = legacy ? lunar_symbol_get_legacy(name) : __symbol_get(name);
	l->calls++;
	l->last = !!addr;
	l->held = -1;
	l->after = -1;
	if (!addr)
		return;
	preempt_disable();
	owner = __module_address((unsigned long)addr);
	preempt_enable();
	/* The reference taken above keeps owner alive until the put. */
	if (owner)
		l->held = module_refcount(owner);
	__symbol_put(name);
	/* The test modules are pinned or stay loaded during the test. */
	if (owner)
		l->after = module_refcount(owner);
}

static int lunar_panel_state_test_command(char *line)
{
	char cmd[16], a[LUNAR_PANEL_STATE_TEST_NAME_LEN];
	char b[LUNAR_PANEL_STATE_TEST_NAME_LEN];
	int p, s, n;

	n = sscanf(line, "%15s %63s", cmd, a);
	if (n == 1 && !strcmp(cmd, "dt_setup"))
		return lunar_panel_state_test_dt_setup();
	if (n == 1 && !strcmp(cmd, "rebind"))
		return lunar_panel_state_test_bind(true, true);
	if (n == 1 && !strcmp(cmd, "unbind"))
		return lunar_panel_state_test_bind(true, false);
	if (n == 1 && !strcmp(cmd, "bind"))
		return lunar_panel_state_test_bind(false, true);
	if (n == 2 && !strcmp(cmd, "legacy")) {
		lunar_panel_state_test_lookup(&lunar_panel_state_test_legacy, a,
					      true);
		return 0;
	}
	if (n == 2 && !strcmp(cmd, "plain")) {
		lunar_panel_state_test_lookup(&lunar_panel_state_test_plain, a,
					      false);
		return 0;
	}
	if (sscanf(line, "%15s %d", cmd, &p) == 2) {
		if (!strcmp(cmd, "panel_add"))
			return lunar_panel_state_test_panel(p, true, false);
		if (!strcmp(cmd, "panel_remove"))
			return lunar_panel_state_test_panel(p, false, false);
		if (!strcmp(cmd, "panel_swap"))
			return lunar_panel_state_test_panel(p, false, true);
	}
	if (sscanf(line, "%15s %d %63s", cmd, &p, a) == 3 &&
	    !strcmp(cmd, "rename"))
		return lunar_panel_state_test_rename(p, a);
	if (sscanf(line, "%15s %d %d %63s %63s", cmd, &p, &s, a, b) == 5 &&
	    !strcmp(cmd, "clients")) {
		lunar_panel_state_test_configure(
			p, lunar_panel_state_test_name(a), s,
			lunar_panel_state_test_name(b));
		return 0;
	}
	return -EINVAL;
}

static ssize_t lunar_panel_state_test_write(struct file *file,
					    const char __user *ubuf, size_t len,
					    loff_t *pos)
{
	char line[160];
	int ret;

	if (!len || len >= sizeof(line))
		return -EINVAL;
	if (copy_from_user(line, ubuf, len))
		return -EFAULT;
	line[len] = '\0';
	mutex_lock(&lunar_panel_state_test_lock);
	ret = lunar_panel_state_test_command(line);
	mutex_unlock(&lunar_panel_state_test_lock);
	return ret ? ret : len;
}

static const char *lunar_panel_state_test_node(unsigned int i)
{
	struct device_node *np = lunar_panel_state_test_nodes[i];

	return np ? kbasename(np->full_name) : "-";
}

static void lunar_panel_state_test_show_lookup(
	struct seq_file *m, const char *name,
	const struct lunar_panel_state_test_lookup *l)
{
	seq_printf(m, "%s_last %d\n", name, l->last);
	seq_printf(m, "%s_refcnt %d %d\n", name, l->held, l->after);
	seq_printf(m, "%s_calls %lu\n", name, l->calls);
}

static int lunar_panel_state_test_show(struct seq_file *m, void *v)
{
	mutex_lock(&lunar_panel_state_test_lock);
	seq_printf(m, "nodes %s %s %s\n", lunar_panel_state_test_node(0),
		   lunar_panel_state_test_node(1),
		   lunar_panel_state_test_node(2));
	lunar_panel_state_test_show_lookup(m, "legacy",
					   &lunar_panel_state_test_legacy);
	lunar_panel_state_test_show_lookup(m, "plain",
					   &lunar_panel_state_test_plain);
	mutex_unlock(&lunar_panel_state_test_lock);
	return 0;
}

static int lunar_panel_state_test_open(struct inode *inode, struct file *file)
{
	return single_open(file, lunar_panel_state_test_show, NULL);
}

static const struct proc_ops lunar_panel_state_test_proc_ops = {
	.proc_open = lunar_panel_state_test_open,
	.proc_read = seq_read,
	.proc_write = lunar_panel_state_test_write,
	.proc_lseek = seq_lseek,
	.proc_release = single_release,
};

static int __init lunar_panel_state_test_init(void)
{
	if (!proc_create(LUNAR_PANEL_STATE_TEST_PROC, 0600, NULL,
			 &lunar_panel_state_test_proc_ops))
		pr_err("cannot create /proc/%s\n", LUNAR_PANEL_STATE_TEST_PROC);
	return 0;
}
late_initcall(lunar_panel_state_test_init);

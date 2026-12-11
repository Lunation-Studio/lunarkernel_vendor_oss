/* SPDX-License-Identifier: GPL-2.0 */
#ifndef LUNAR_RUST_LUNAR_CSRC_SUBSYSTEMS_H
#define LUNAR_RUST_LUNAR_CSRC_SUBSYSTEMS_H
#include <linux/cpufreq.h>
#include <linux/notifier.h>
#include <linux/workqueue.h>
#include <linux/thermal.h>
/* The elevator sysfs entry is private to block/ on both supported branches. */
#include <../block/elevator.h>
#include <drm/drm_panel.h>

/* Process context. Policy references cover every call and the request's lifetime. */
unsigned int lunar_rust_helper_policy_cpu(struct cpufreq_policy *policy);
unsigned int lunar_rust_helper_policy_related(struct cpufreq_policy *policy);
unsigned int
lunar_rust_helper_policy_frequency_count(struct cpufreq_policy *policy);
unsigned int lunar_rust_helper_policy_frequency(struct cpufreq_policy *policy,
						unsigned int index);
void *lunar_rust_helper_freq_qos_add(struct cpufreq_policy *policy,
				     bool minimum, int value);
int lunar_rust_helper_freq_qos_update(void *request, int value);
void lunar_rust_helper_freq_qos_remove(void *request);

struct workqueue_struct *lunar_rust_helper_ordered_queue(const char *name,
							 unsigned int flags);

/* Work storage must remain pinned through cancel; a NULL queue means system_wq. */
void lunar_rust_helper_delayed_init(struct delayed_work *work, work_func_t run,
				    void (*timer)(struct timer_list *));
/* As above with a deferrable timer: an idle CPU does not wake up for it. */
void lunar_rust_helper_delayed_init_deferrable(
	struct delayed_work *work, work_func_t run,
	void (*timer)(struct timer_list *));
bool lunar_rust_helper_delayed_queue(struct workqueue_struct *queue,
				     struct delayed_work *work,
				     unsigned long delay);

/* The blocking notifier borrows data until return; unregister drains changed_work.
 * A get/put device reference alone DOES NOT keep provider desc/data/code alive.
 * Raw get/put/property helpers require separate exclusion of provider unregister.
 */
bool lunar_rust_helper_supply_name_matches(void *data, const char *name);
int lunar_rust_helper_supply_notifier_register(struct notifier_block *nb);
void lunar_rust_helper_supply_notifier_unregister(struct notifier_block *nb);
/* Raw references retain the device only. Callers must independently exclude provider
 * unregister until after put; no safe owned provider handle may be built from these.
 */
void *lunar_rust_helper_supply_get(const char *name);
void lunar_rust_helper_supply_put(void *supply);
int lunar_rust_helper_supply_online(void *supply, int *value);

struct device_node *lunar_rust_helper_node_find(const char *name);
void lunar_rust_helper_node_put(struct device_node *node);
char *lunar_rust_helper_node_string(struct device_node *node, const char *name);
void lunar_rust_helper_string_free(char *value);
int lunar_rust_helper_node_panel_count(struct device_node *node);
struct drm_panel *lunar_rust_helper_node_panel_at(struct device_node *node,
						  int index);
/* The elevator core retains this queue under sysfs_lock through the callback. */
void *lunar_rust_helper_elevator_data(struct elevator_queue *queue);
#endif

// SPDX-License-Identifier: GPL-2.0
/* A separate translation unit preserves the DWARF of other helper exports. */
#include <linux/export.h>
#include <linux/pm_qos.h>
#include <linux/power_supply.h>
#include <linux/slab.h>
#include "subsystems.h"

unsigned int lunar_rust_helper_policy_cpu(struct cpufreq_policy *policy)
{
	unsigned int cpu;

	down_read(&policy->rwsem);
	cpu = policy->cpu;
	up_read(&policy->rwsem);
	return cpu;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_policy_cpu);

unsigned int lunar_rust_helper_policy_related(struct cpufreq_policy *policy)
{
	unsigned int mask;

	down_read(&policy->rwsem);
	mask = cpumask_bits(policy->related_cpus)[0] & U32_MAX;
	up_read(&policy->rwsem);
	return mask;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_policy_related);

unsigned int
lunar_rust_helper_policy_frequency_count(struct cpufreq_policy *policy)
{
	struct cpufreq_frequency_table *entry;
	unsigned int count = 0;

	down_read(&policy->rwsem);
	if (!policy_is_inactive(policy) && policy->freq_table) {
		cpufreq_for_each_valid_entry(entry, policy->freq_table)
			count++;
	}
	up_read(&policy->rwsem);
	return count;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_policy_frequency_count);

unsigned int lunar_rust_helper_policy_frequency(struct cpufreq_policy *policy,
						unsigned int index)
{
	struct cpufreq_frequency_table *entry;
	unsigned int frequency = 0;

	down_read(&policy->rwsem);
	if (!policy_is_inactive(policy) && policy->freq_table) {
		cpufreq_for_each_valid_entry(entry, policy->freq_table) {
			if (!index--) {
				frequency = entry->frequency;
				break;
			}
		}
	}
	up_read(&policy->rwsem);
	return frequency;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_policy_frequency);

void *lunar_rust_helper_freq_qos_add(struct cpufreq_policy *policy,
				     bool minimum, int value)
{
	struct freq_qos_request *request =
		kzalloc(sizeof(*request), GFP_KERNEL);
	int error;

	if (!request)
		return ERR_PTR(-ENOMEM);
	error = freq_qos_add_request(&policy->constraints, request,
				     minimum ? FREQ_QOS_MIN : FREQ_QOS_MAX,
				     value);
	if (error < 0) {
		kfree(request);
		return ERR_PTR(error);
	}
	return request;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_freq_qos_add);

int lunar_rust_helper_freq_qos_update(void *request, int value)
{
	return freq_qos_update_request(request, value);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_freq_qos_update);

void lunar_rust_helper_freq_qos_remove(void *request)
{
	freq_qos_remove_request(request);
	kfree(request);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_freq_qos_remove);

void lunar_rust_helper_delayed_init(struct delayed_work *work, work_func_t run,
				    void (*timer)(struct timer_list *))
{
	/* Rust supplies the original delayed_work_timer_fn address from the existing
	 * kernel bindings. The workqueue core checks this exact identity. Keeping
	 * address acquisition in Rust also avoids a C-only external typeid global.
	 */
	INIT_WORK(&work->work, run);
	timer_setup(&work->timer, timer, TIMER_IRQSAFE);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_delayed_init);

void lunar_rust_helper_delayed_init_deferrable(
	struct delayed_work *work, work_func_t run,
	void (*timer)(struct timer_list *))
{
	/* INIT_DEFERRABLE_WORK(), with the timer callback from Rust as above. */
	INIT_WORK(&work->work, run);
	timer_setup(&work->timer, timer, TIMER_DEFERRABLE | TIMER_IRQSAFE);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_delayed_init_deferrable);

bool lunar_rust_helper_delayed_queue(struct workqueue_struct *queue,
				     struct delayed_work *work,
				     unsigned long delay)
{
	queue = queue ? queue : system_wq;
	/* Immediate work follows the ordinary queue_work path, including its trace
	 * and probe observations. Cancellation still owns this embedded work item.
	 */
	if (!delay)
		return queue_work(queue, &work->work);
	return queue_delayed_work(queue, work, delay);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_delayed_queue);

bool lunar_rust_helper_supply_name_matches(void *data, const char *name)
{
	struct power_supply *supply = data;

	return supply && supply->desc && supply->desc->name &&
	       !strcmp(supply->desc->name, name);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_name_matches);

int lunar_rust_helper_supply_notifier_register(struct notifier_block *nb)
{
	return power_supply_reg_notifier(nb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_notifier_register);

void lunar_rust_helper_supply_notifier_unregister(struct notifier_block *nb)
{
	power_supply_unreg_notifier(nb);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_notifier_unregister);

void *lunar_rust_helper_supply_get(const char *name)
{
	return power_supply_get_by_name(name);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_get);

void lunar_rust_helper_supply_put(void *supply)
{
	power_supply_put(supply);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_put);

int lunar_rust_helper_supply_online(void *supply, int *value)
{
	union power_supply_propval property = {};
	int error = power_supply_get_property(supply, POWER_SUPPLY_PROP_ONLINE,
					      &property);
	*value = property.intval;
	return error;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_supply_online);

/* Consumer-owned ABI witnesses contain no subsystem behavior. */
#define LUNAR_ABI_WITNESS(ret, name, args, value) \
	ret name args                             \
	{                                         \
		return value;                     \
	}                                         \
	EXPORT_SYMBOL_GPL(name);
#include <lunar/optional_abi.h>
#undef LUNAR_ABI_WITNESS

struct workqueue_struct *lunar_rust_helper_ordered_queue(const char *name,
							 unsigned int flags)
{
	return alloc_ordered_workqueue("%s", flags, name);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_ordered_queue);

struct device_node *lunar_rust_helper_node_find(const char *name)
{
	return of_find_node_by_name(NULL, name);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_find);

void lunar_rust_helper_node_put(struct device_node *node)
{
	of_node_put(node);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_put);

char *lunar_rust_helper_node_string(struct device_node *node, const char *name)
{
	const char *value;
	char *copy;
	int error = of_property_read_string(node, name, &value);

	if (error)
		return ERR_PTR(error);
	copy = kstrdup(value, GFP_KERNEL);
	return copy ? copy : ERR_PTR(-ENOMEM);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_string);

void lunar_rust_helper_string_free(char *value)
{
	kfree(value);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_string_free);

int lunar_rust_helper_node_panel_count(struct device_node *node)
{
	return of_count_phandle_with_args(node, "panel", NULL);
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_panel_count);

struct drm_panel *lunar_rust_helper_node_panel_at(struct device_node *node,
						  int index)
{
	struct of_phandle_args args = {};
	struct drm_panel *panel;

	of_parse_phandle_with_args(node, "panel", NULL, index, &args);
	panel = of_drm_find_panel(args.np);
	of_node_put(args.np);
	return panel;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_node_panel_at);

void *lunar_rust_helper_elevator_data(struct elevator_queue *queue)
{
	return queue->elevator_data;
}
EXPORT_SYMBOL_GPL(lunar_rust_helper_elevator_data);

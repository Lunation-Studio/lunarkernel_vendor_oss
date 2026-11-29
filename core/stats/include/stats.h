/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Statistics of the lunar core: per-feature directories under
 * /sys/kernel/lunar, one "stats" file of per-CPU counters in each, and
 * overhead timing behind a static key.
 *
 *	static DEFINE_PER_CPU(u64[2], my_values);
 *	static const char *const my_names[] = { "events", "drops" };
 *	static struct lunar_stats_file my_stats = {
 *		.names = my_names,
 *		.nr = ARRAY_SIZE(my_names),
 *		.values = (u64 __percpu *)&my_values,
 *	};
 *
 *	dir = lunar_stats_dir_get("kernel", "my_feature");
 *	lunar_stats_file_add(dir, &my_stats);
 *	lunar_stats_inc(&my_stats, 0);
 */
#ifndef _LUNAR_STATS_H
#define _LUNAR_STATS_H

#include <linux/jump_label.h>
#include <linux/kobject.h>
#include <linux/list.h>
#include <linux/percpu.h>
#include <linux/sched/clock.h>
#include <linux/types.h>

struct kobject;

/* /sys/kernel/lunar/<subsys>/<feature>/, reference counted. */
struct lunar_stats_dir;

/*
 * One "stats" file: nr counters, one line "<name> <sum over CPUs>" each.
 * values points to nr consecutive u64 per CPU. A timed pair is two
 * adjacent counters named "<x>_ns" and "<x>_timed".
 */
struct lunar_stats_file {
	const char *const *names;
	unsigned int nr;
	u64 __percpu *values;
	/*
	 * Optional. Called in process context at the start of every read,
	 * before the counters are summed, so the file can bring values that
	 * it accumulates lazily up to date.
	 */
	void (*flush)(struct lunar_stats_file *file);
	/* Private to core/stats. */
	struct kobj_attribute attr;
	struct list_head node;
};

DECLARE_STATIC_KEY_FALSE(lunar_stats_overhead);

/* Process context. Names are [a-z0-9_]{1,31}. NULL on failure. */
struct lunar_stats_dir *lunar_stats_dir_get(const char *subsys,
					    const char *feature);
void lunar_stats_dir_put(struct lunar_stats_dir *dir);
struct kobject *lunar_stats_dir_kobj(struct lunar_stats_dir *dir);
int lunar_stats_file_add(struct lunar_stats_dir *dir,
			 struct lunar_stats_file *file);
void lunar_stats_file_remove(struct lunar_stats_dir *dir,
			     struct lunar_stats_file *file);
u64 lunar_stats_sum(const struct lunar_stats_file *file, unsigned int idx);

/* Any context. */
static inline void lunar_stats_add(struct lunar_stats_file *file,
				   unsigned int idx, u64 n)
{
	this_cpu_add(*(file->values + idx), n);
}

static inline void lunar_stats_inc(struct lunar_stats_file *file,
				   unsigned int idx)
{
	lunar_stats_add(file, idx, 1);
}

/* Returns 0 when overhead timing is off. */
static inline u64 lunar_stats_timed_start(void)
{
	if (!static_branch_unlikely(&lunar_stats_overhead))
		return 0;
	return local_clock() | 1;
}

/*
 * ns_idx is the "<x>_ns" counter; ns_idx + 1 is "<x>_timed". start may be
 * one more than the clock it was taken from, so an end reading of the same
 * value, or of an earlier one on another CPU, adds 0.
 */
static inline void lunar_stats_timed_end(struct lunar_stats_file *file,
					 unsigned int ns_idx, u64 start)
{
	u64 now;

	if (!start)
		return;
	now = local_clock();
	lunar_stats_add(file, ns_idx, now > start ? now - start : 0);
	lunar_stats_inc(file, ns_idx + 1);
}

#endif /* _LUNAR_STATS_H */

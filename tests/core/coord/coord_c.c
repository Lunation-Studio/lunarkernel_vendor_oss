// SPDX-License-Identifier: GPL-2.0
/*
 * C half of the core coordination test: calls every function of
 * <lunar/stats.h>, <lunar/state.h> and <lunar/ctx.h> once (the three hint
 * claim functions are only linked, see below) and subscribes to category through
 * the C interface, to show that the headers stand on their own and link;
 * wraps the test hooks of core/ctx for the Rust half and starts the boost
 * half (coord_boost.c), which calls <lunar/boost.h> on command.
 */

#define pr_fmt(fmt) "lunar_coord_test: " fmt

#include <linux/atomic.h>
#include <linux/kobject.h>
#include <linux/notifier.h>
#include <linux/percpu.h>
#include <linux/printk.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/sched/task.h>
#include <lunar/ctx.h>
#include <lunar/ctx_test.h>
#include <lunar/state.h>
#include <lunar/stats.h>

#include "coord_boost.h"
#include "coord_c.h"

static DEFINE_PER_CPU(u64[3], coord_c_values);
static const char *const coord_c_names[] = { "calls", "call_ns", "call_timed" };
static struct lunar_stats_file coord_c_stats = {
	.names = coord_c_names,
	.nr = ARRAY_SIZE(coord_c_names),
	.values = (u64 __percpu *)&coord_c_values,
};

static atomic64_t coord_c_seen;

static int coord_c_notify(struct notifier_block *nb, unsigned long topic,
			  void *data)
{
	const struct lunar_state_event *ev = data;

	if (topic == LUNAR_STATE_CATEGORY && ev->topic == topic)
		atomic64_inc(&coord_c_seen);
	return NOTIFY_OK;
}

static struct notifier_block coord_c_nb = {
	.notifier_call = coord_c_notify,
};

static struct lunar_state_provider coord_c_provider = {
	.name = "coord_c",
	.priority = LUNAR_STATE_PRIO_GENERIC,
};

int lunar_coord_c_init(void)
{
	int (*hint_claim)(enum lunar_ctx_hint h, const void *owner);
	void (*hint_set)(struct task_struct *p, enum lunar_ctx_hint h,
			 const void *owner, bool on);
	void (*hint_release)(enum lunar_ctx_hint h, const void *owner);
	struct lunar_state_top_app top;
	struct lunar_ctx_proc proc;
	struct lunar_stats_dir *dir;
	u64 start = lunar_stats_timed_start();
	int ret;

	dir = lunar_stats_dir_get("test", "coord_c");
	if (!dir)
		return -ENOMEM;
	ret = lunar_stats_file_add(dir, &coord_c_stats);
	if (ret) {
		lunar_stats_dir_put(dir);
		return ret;
	}
	lunar_stats_inc(&coord_c_stats, 0);
	lunar_stats_add(&coord_c_stats, 0, 1);
	lunar_stats_timed_end(&coord_c_stats, 1, start);

	ret = lunar_state_register(LUNAR_STATE_CATEGORY, &coord_c_nb);
	if (ret)
		return ret;
	ret = lunar_state_provider_add(LUNAR_STATE_THERMAL, &coord_c_provider);
	if (ret)
		return ret;
	lunar_state_report(&coord_c_provider, LUNAR_STATE_UNKNOWN);
	lunar_state_provider_remove(&coord_c_provider);
	ret = lunar_coord_boost_init();
	if (ret)
		return ret;

	lunar_ctx_proc(current, &proc);
	/*
	 * The hint claim functions are linked through typed pointers, not
	 * called: a kernel may build in the real source of a hint next to the
	 * fixture, and a claim here would make that source fail to load.
	 */
	hint_claim = lunar_ctx_hint_claim;
	hint_set = lunar_ctx_hint_set;
	hint_release = lunar_ctx_hint_release;
	pr_info("C headers: hint claim %ps %ps %ps\n", hint_claim, hint_set,
		hint_release);
	pr_info("C headers: stats %s %llu, display %llu raw %llu since %u, top_app %d, ctx group %d render %d frozen %d tier %d proc %d now %u hints %u\n",
		kobject_name(lunar_stats_dir_kobj(dir)),
		lunar_stats_sum(&coord_c_stats, 0),
		lunar_state_get(LUNAR_STATE_DISPLAY),
		lunar_state_get_raw(LUNAR_STATE_DISPLAY),
		lunar_state_since_ms(LUNAR_STATE_DISPLAY),
		lunar_state_top_app(&top), lunar_ctx_group(current),
		lunar_ctx_render(current), lunar_ctx_frozen(current),
		lunar_ctx_tier(current), proc.group, lunar_ctx_now_ms(),
		lunar_ctx_hints(current));
	return 0;
}

u64 lunar_coord_c_events(void)
{
	return atomic64_read(&coord_c_seen);
}

int lunar_coord_c_seed(pid_t tid, u32 group)
{
	struct task_struct *p;

	rcu_read_lock();
	p = find_task_by_vpid(tid);
	if (p)
		get_task_struct(p);
	rcu_read_unlock();
	if (!p)
		return -ESRCH;
	lunar_ctx_test_seed(p, group);
	put_task_struct(p);
	return 0;
}

void lunar_coord_c_advance(u32 ms)
{
	lunar_ctx_test_advance_ms(ms);
}

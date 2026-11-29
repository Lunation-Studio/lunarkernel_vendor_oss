// SPDX-License-Identifier: GPL-2.0
/*
 * Boost accounting of the lunar core.
 *
 * State, one 64-bit word per task in the task area of core/ext and one
 * static word for the global boosts:
 *
 *  - bits 0-14: the kinds held (enum lunar_boost_kind, or enum
 *    lunar_boost_global for the global word);
 *  - bit 15: the task passed sched_process_exit; later calls are only
 *    counted (calls_after_exit) and change nothing;
 *  - bits 16-63: when the kinds last changed, the low 48 bits of
 *    local_clock() in µs. Differences are taken modulo 2^48.
 *
 * Every change is one compare-and-exchange of the word, with the clock
 * read again on each try. The CPU whose exchange succeeds attributes the
 * time since the old stamp to the old kinds, so concurrent grants and
 * drops neither lose nor count a period twice. No locks, any context;
 * only lunar_boost_clear_all() sleeps and takes tasklist_lock.
 *
 * A period still open is closed by the flush callback of the stats file,
 * which walks every thread when the file is read, and by the
 * sched_process_exit probe. Nothing here changes a decision: a source
 * that removes its calls behaves the same.
 */

#define pr_fmt(fmt) "lunar: boost: " fmt

#include <linux/atomic.h>
#include <linux/bitops.h>
#include <linux/bits.h>
#include <linux/build_bug.h>
#include <linux/init.h>
#include <linux/math64.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/sched/clock.h>
#include <linux/sched/rt.h>
#include <linux/sched/signal.h>
#include <linux/sched/task.h>
#include <linux/spinlock.h>
#include <linux/time64.h>
#include <linux/tracepoint.h>
#include <linux/version.h>
#include <trace/events/sched.h>
#include <lunar/boost.h>
#include <lunar/boost_test.h>
#include <lunar/ext.h>
#include <lunar/stats.h>

#define CREATE_TRACE_POINTS
#include "lunar_boost_trace.h"

#define BOOST_KINDS GENMASK_ULL(14, 0)
#define BOOST_EXITED BIT_ULL(15)
#define BOOST_TS_SHIFT 16
#define BOOST_TS_MASK GENMASK_ULL(47, 0)

#define BOOST_BIT(k) BIT_ULL(k)
#define BOOST_MVP_VIP (BOOST_BIT(LUNAR_BOOST_MVP) | BOOST_BIT(LUNAR_BOOST_VIP))
#define BOOST_MVP_RT (BOOST_BIT(LUNAR_BOOST_MVP) | BOOST_BIT(LUNAR_BOOST_RT))
#define BOOST_VIP_RT (BOOST_BIT(LUNAR_BOOST_VIP) | BOOST_BIT(LUNAR_BOOST_RT))
#define BOOST_MVP_VIP_RT (BOOST_MVP_VIP | BOOST_BIT(LUNAR_BOOST_RT))

static_assert(LUNAR_BOOST_NR_KINDS <= 15);
static_assert(LUNAR_BOOST_NR_GLOBALS <= 15);

struct boost_task {
	atomic64_t word;
};

/* The lines of /sys/kernel/lunar/core/boost/stats, in this order; only append. */
enum {
	BOOST_STAT_GRANT_CALLS,
	BOOST_STAT_DROP_CALLS,
	BOOST_STAT_REGRANTS,
	BOOST_STAT_DROPS_UNHELD,
	BOOST_STAT_CALLS_AFTER_EXIT,
	BOOST_STAT_EXITS_BOOSTED,
	BOOST_STAT_CLEAR_ALLS,
	BOOST_STAT_FLUSHES,
	BOOST_STAT_BOOSTED_US,
	BOOST_STAT_STACKED_US,
	/* Three per kind, in the order of enum lunar_boost_kind. */
	BOOST_STAT_MVP_GRANTS,
	BOOST_STAT_MVP_US,
	BOOST_STAT_MVP_STACKED_US,
	BOOST_STAT_VIP_GRANTS,
	BOOST_STAT_VIP_US,
	BOOST_STAT_VIP_STACKED_US,
	BOOST_STAT_RT_GRANTS,
	BOOST_STAT_RT_US,
	BOOST_STAT_RT_STACKED_US,
	BOOST_STAT_MVP_VIP_US,
	BOOST_STAT_MVP_RT_US,
	BOOST_STAT_VIP_RT_US,
	BOOST_STAT_MVP_VIP_RT_US,
	BOOST_STAT_RT_RECONCILED,
	BOOST_STAT_GLOBAL_BOOSTED_US,
	BOOST_STAT_GLOBAL_STACKED_US,
	/* Two per global boost, in the order of enum lunar_boost_global. */
	BOOST_STAT_SCHED_BOOST_GRANTS,
	BOOST_STAT_SCHED_BOOST_US,
	BOOST_STAT_INPUT_GRANTS,
	BOOST_STAT_INPUT_US,
	BOOST_STAT_POWERSAVE_GRANTS,
	BOOST_STAT_POWERSAVE_US,
	BOOST_STAT_GAME_FLOOR_GRANTS,
	BOOST_STAT_GAME_FLOOR_US,
	BOOST_STAT_CALL_NS,
	BOOST_STAT_CALL_TIMED,
	BOOST_STAT_FLUSH_NS,
	BOOST_STAT_FLUSH_TIMED,
	BOOST_STAT_EXIT_NS,
	BOOST_STAT_EXIT_TIMED,
	BOOST_NR_STATS,
};

#define BOOST_STAT_KIND(k) (BOOST_STAT_MVP_GRANTS + 3 * (k))
#define BOOST_STAT_GLOBAL(g) (BOOST_STAT_SCHED_BOOST_GRANTS + 2 * (g))

static_assert(BOOST_STAT_KIND(LUNAR_BOOST_RT) == BOOST_STAT_RT_GRANTS);
static_assert(BOOST_STAT_KIND(LUNAR_BOOST_NR_KINDS) == BOOST_STAT_MVP_VIP_US);
static_assert(BOOST_STAT_GLOBAL(LUNAR_BOOST_GAME_FLOOR) ==
	      BOOST_STAT_GAME_FLOOR_GRANTS);
static_assert(BOOST_STAT_GLOBAL(LUNAR_BOOST_NR_GLOBALS) == BOOST_STAT_CALL_NS);

static const char *const boost_stat_names[BOOST_NR_STATS] = {
	"grant_calls",	     "drop_calls",	  "regrants",
	"drops_unheld",	     "calls_after_exit",  "exits_boosted",
	"clear_alls",	     "flushes",		  "boosted_us",
	"stacked_us",	     "mvp_grants",	  "mvp_us",
	"mvp_stacked_us",    "vip_grants",	  "vip_us",
	"vip_stacked_us",    "rt_grants",	  "rt_us",
	"rt_stacked_us",     "mvp_vip_us",	  "mvp_rt_us",
	"vip_rt_us",	     "mvp_vip_rt_us",	  "rt_reconciled",
	"global_boosted_us", "global_stacked_us", "sched_boost_grants",
	"sched_boost_us",    "input_grants",	  "input_us",
	"powersave_grants",  "powersave_us",	  "game_floor_grants",
	"game_floor_us",     "call_ns",		  "call_timed",
	"flush_ns",	     "flush_timed",	  "exit_ns",
	"exit_timed",
};

static DEFINE_PER_CPU(u64[BOOST_NR_STATS], boost_stat_values);

static void boost_flush(struct lunar_stats_file *file);

static struct lunar_stats_file boost_stats = {
	.names = boost_stat_names,
	.nr = BOOST_NR_STATS,
	.values = (u64 __percpu *)&boost_stat_values,
	.flush = boost_flush,
};

static inline void boost_add(unsigned int idx, u64 n)
{
	lunar_stats_add(&boost_stats, idx, n);
}

static inline void boost_inc(unsigned int idx)
{
	lunar_stats_inc(&boost_stats, idx);
}

static atomic64_t boost_global_word;

static u64 boost_now_offset;

static atomic64_t *boost_word(const struct task_struct *p)
{
	return &lunar_task_ext(p, struct boost_task)->word;
}

static u64 boost_now_us(void)
{
	u64 us = div_u64(local_clock(), NSEC_PER_USEC);

	if (IS_ENABLED(CONFIG_LUNAR_CORE_BOOST_TEST_HOOKS))
		us += READ_ONCE(boost_now_offset);
	return us & BOOST_TS_MASK;
}

enum boost_op {
	BOOST_OP_GRANT,
	BOOST_OP_DROP,
	/* Close the open period; the kinds stay. */
	BOOST_OP_CLOSE,
	/* Close the last period, drop every kind and set the exited bit. */
	BOOST_OP_EXIT,
};

enum boost_res {
	/* The word changed; the step holds what to attribute. */
	BOOST_RES_DONE,
	/* Nothing to do: drop of an unheld kind, close with no kind held. */
	BOOST_RES_NOOP,
	/* The task passed sched_process_exit. */
	BOOST_RES_EXITED,
};

struct boost_step {
	/* The kinds held before and after. */
	u32 before;
	u32 after;
	/* The time to attribute to before. */
	u64 us;
};

/* One change of a state word; bit is the kind of a grant or drop. */
static enum boost_res boost_change(atomic64_t *word, enum boost_op op, u64 bit,
				   struct boost_step *st)
{
	s64 old = atomic64_read(word);
	u64 kinds, next, now, stamp, us;

	do {
		if (old & BOOST_EXITED)
			return BOOST_RES_EXITED;
		kinds = old & BOOST_KINDS;
		switch (op) {
		case BOOST_OP_GRANT:
			next = kinds | bit;
			break;
		case BOOST_OP_DROP:
			if (!(kinds & bit))
				return BOOST_RES_NOOP;
			next = kinds & ~bit;
			break;
		case BOOST_OP_CLOSE:
			if (!kinds)
				return BOOST_RES_NOOP;
			next = kinds;
			break;
		default:
			next = BOOST_EXITED;
			break;
		}
		/* Read on every try: a stamp written by a retry is never older. */
		now = boost_now_us();
		stamp = (u64)old >> BOOST_TS_SHIFT;
		us = (now - stamp) & BOOST_TS_MASK;
		if (!kinds) {
			us = 0;
		} else if (us > BOOST_TS_MASK / 2) {
			/* The clock of the CPU that wrote stamp was ahead. */
			us = 0;
			now = stamp;
		}
		next |= now << BOOST_TS_SHIFT;
	} while (!atomic64_try_cmpxchg(word, &old, (s64)next));

	st->before = old & BOOST_KINDS;
	st->after = next & BOOST_KINDS;
	st->us = us;
	return BOOST_RES_DONE;
}

/* Attributes us to the task kinds that were held. */
static void boost_account(u32 kinds, u64 us)
{
	bool stacked = hweight32(kinds) >= 2;
	unsigned long held = kinds;
	unsigned int k;

	if (!kinds || !us)
		return;
	boost_add(BOOST_STAT_BOOSTED_US, us);
	if (stacked)
		boost_add(BOOST_STAT_STACKED_US, us);
	for_each_set_bit(k, &held, LUNAR_BOOST_NR_KINDS) {
		boost_add(BOOST_STAT_KIND(k) + 1, us);
		if (stacked)
			boost_add(BOOST_STAT_KIND(k) + 2, us);
	}
	switch (kinds) {
	case BOOST_MVP_VIP:
		boost_add(BOOST_STAT_MVP_VIP_US, us);
		break;
	case BOOST_MVP_RT:
		boost_add(BOOST_STAT_MVP_RT_US, us);
		break;
	case BOOST_VIP_RT:
		boost_add(BOOST_STAT_VIP_RT_US, us);
		break;
	case BOOST_MVP_VIP_RT:
		boost_add(BOOST_STAT_MVP_VIP_RT_US, us);
		break;
	}
}

/* Attributes us to the global boosts that were held. */
static void boost_account_global(u32 globals, u64 us)
{
	unsigned long held = globals;
	unsigned int g;

	if (!globals || !us)
		return;
	boost_add(BOOST_STAT_GLOBAL_BOOSTED_US, us);
	if (hweight32(globals) >= 2)
		boost_add(BOOST_STAT_GLOBAL_STACKED_US, us);
	for_each_set_bit(g, &held, LUNAR_BOOST_NR_GLOBALS)
		boost_add(BOOST_STAT_GLOBAL(g) + 1, us);
}

/*
 * Drops k from p without counting a call: for lunar_boost_clear_all() and
 * the RT reconciliation. Returns whether k was held.
 */
static bool boost_drop_held(struct task_struct *p, unsigned int k)
{
	struct boost_step st;

	if (boost_change(boost_word(p), BOOST_OP_DROP, BOOST_BIT(k), &st) !=
	    BOOST_RES_DONE)
		return false;
	boost_account(st.before, st.us);
	trace_lunar_boost_drop(p, k, st.before, st.after);
	return true;
}

/*
 * RT that os_cpu_qs set can be reverted behind its back (the binder
 * preset, sched_setscheduler from user space). Drops rt when p holds it
 * but is no longer an RT task; returns whether it did.
 */
static bool boost_reconcile_rt(struct task_struct *p)
{
	if (!(atomic64_read(boost_word(p)) & BOOST_BIT(LUNAR_BOOST_RT)) ||
	    rt_task(p))
		return false;
	if (!boost_drop_held(p, LUNAR_BOOST_RT))
		return false;
	boost_inc(BOOST_STAT_RT_RECONCILED);
	return true;
}

void lunar_boost_grant(struct task_struct *p, enum lunar_boost_kind k,
		       u32 reason)
{
	u64 start = lunar_stats_timed_start();
	struct boost_step st;

	if (WARN_ON_ONCE((unsigned int)k >= LUNAR_BOOST_NR_KINDS))
		return;
	/* A task on a WALT MVP list is a fair task, not an RT one. */
	if (k == LUNAR_BOOST_MVP)
		boost_reconcile_rt(p);
	switch (boost_change(boost_word(p), BOOST_OP_GRANT, BOOST_BIT(k),
			     &st)) {
	case BOOST_RES_EXITED:
		boost_inc(BOOST_STAT_CALLS_AFTER_EXIT);
		goto out;
	case BOOST_RES_NOOP:
		goto out;
	case BOOST_RES_DONE:
		break;
	}
	boost_inc(BOOST_STAT_GRANT_CALLS);
	boost_account(st.before, st.us);
	if (st.before & BOOST_BIT(k))
		boost_inc(BOOST_STAT_REGRANTS);
	else
		boost_inc(BOOST_STAT_KIND(k));
	trace_lunar_boost_grant(p, k, reason, st.before, st.after);
out:
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_CALL_NS, start);
}

void lunar_boost_drop(struct task_struct *p, enum lunar_boost_kind k)
{
	u64 start = lunar_stats_timed_start();
	struct boost_step st;

	if (WARN_ON_ONCE((unsigned int)k >= LUNAR_BOOST_NR_KINDS))
		return;
	switch (boost_change(boost_word(p), BOOST_OP_DROP, BOOST_BIT(k), &st)) {
	case BOOST_RES_EXITED:
		boost_inc(BOOST_STAT_CALLS_AFTER_EXIT);
		break;
	case BOOST_RES_NOOP:
		boost_inc(BOOST_STAT_DROP_CALLS);
		boost_inc(BOOST_STAT_DROPS_UNHELD);
		break;
	case BOOST_RES_DONE:
		boost_inc(BOOST_STAT_DROP_CALLS);
		boost_account(st.before, st.us);
		trace_lunar_boost_drop(p, k, st.before, st.after);
		break;
	}
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_CALL_NS, start);
}

u32 lunar_boost_kinds(const struct task_struct *p)
{
	return atomic64_read(boost_word(p)) & BOOST_KINDS;
}

void lunar_boost_global_grant(enum lunar_boost_global g, u32 reason)
{
	u64 start = lunar_stats_timed_start();
	struct boost_step st;

	if (WARN_ON_ONCE((unsigned int)g >= LUNAR_BOOST_NR_GLOBALS))
		return;
	/* The global word never has the exited bit; a grant always writes. */
	if (boost_change(&boost_global_word, BOOST_OP_GRANT, BOOST_BIT(g),
			 &st) != BOOST_RES_DONE)
		goto out;
	boost_inc(BOOST_STAT_GRANT_CALLS);
	boost_account_global(st.before, st.us);
	if (st.before & BOOST_BIT(g))
		boost_inc(BOOST_STAT_REGRANTS);
	else
		boost_inc(BOOST_STAT_GLOBAL(g));
	trace_lunar_boost_grant(NULL, g, reason, st.before, st.after);
out:
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_CALL_NS, start);
}

void lunar_boost_global_drop(enum lunar_boost_global g)
{
	u64 start = lunar_stats_timed_start();
	struct boost_step st;

	if (WARN_ON_ONCE((unsigned int)g >= LUNAR_BOOST_NR_GLOBALS))
		return;
	boost_inc(BOOST_STAT_DROP_CALLS);
	if (boost_change(&boost_global_word, BOOST_OP_DROP, BOOST_BIT(g),
			 &st) == BOOST_RES_DONE) {
		boost_account_global(st.before, st.us);
		trace_lunar_boost_drop(NULL, g, st.before, st.after);
	} else {
		boost_inc(BOOST_STAT_DROPS_UNHELD);
	}
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_CALL_NS, start);
}

u32 lunar_boost_globals(void)
{
	return atomic64_read(&boost_global_word) & BOOST_KINDS;
}

void lunar_boost_clear_all(enum lunar_boost_kind k)
{
	struct task_struct *g, *p;

	might_sleep();
	if (WARN_ON_ONCE((unsigned int)k >= LUNAR_BOOST_NR_KINDS))
		return;
	/*
	 * A grant that still saw its source active runs inside an RCU
	 * read-side section, or with preemption off under a run-queue lock;
	 * let those finish first.
	 */
	synchronize_rcu();
	/* Not RCU alone: an exec that swaps the leader could hide a thread. */
	read_lock(&tasklist_lock);
	for_each_process_thread(g, p)
		if (atomic64_read(boost_word(p)) & BOOST_BIT(k))
			boost_drop_held(p, k);
	read_unlock(&tasklist_lock);
	boost_inc(BOOST_STAT_CLEAR_ALLS);
}

/*
 * The flush callback of the stats file: closes the open period of every
 * thread that holds a kind, and of the global word, so that a boost held
 * across two reads shows up in both. Best effort: a thread that the walk
 * misses (an exec in progress) is closed at its next change.
 */
static void boost_flush(struct lunar_stats_file *file)
{
	u64 start = lunar_stats_timed_start();
	struct task_struct *g, *p;
	struct boost_step st;

	rcu_read_lock();
	for_each_process_thread(g, p) {
		atomic64_t *word = boost_word(p);

		if (!(atomic64_read(word) & BOOST_KINDS))
			continue;
		/* Dropping rt closes the period as well. */
		if (boost_reconcile_rt(p))
			continue;
		if (boost_change(word, BOOST_OP_CLOSE, 0, &st) ==
		    BOOST_RES_DONE)
			boost_account(st.before, st.us);
	}
	rcu_read_unlock();
	if (boost_change(&boost_global_word, BOOST_OP_CLOSE, 0, &st) ==
	    BOOST_RES_DONE)
		boost_account_global(st.before, st.us);
	boost_inc(BOOST_STAT_FLUSHES);
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_FLUSH_NS, start);
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
static void boost_exit(void *data, struct task_struct *p, bool group_dead)
#else
static void boost_exit(void *data, struct task_struct *p)
#endif
{
	u64 start = lunar_stats_timed_start();
	struct boost_step st;

	if (boost_change(boost_word(p), BOOST_OP_EXIT, 0, &st) ==
		    BOOST_RES_DONE &&
	    st.before) {
		boost_account(st.before, st.us);
		boost_inc(BOOST_STAT_EXITS_BOOSTED);
	}
	lunar_stats_timed_end(&boost_stats, BOOST_STAT_EXIT_NS, start);
}

#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST_TEST_HOOKS)
void lunar_boost_test_advance_us(u32 us)
{
	WRITE_ONCE(boost_now_offset, READ_ONCE(boost_now_offset) + us);
}
#endif

static int __init lunar_boost_init(void)
{
	struct lunar_stats_dir *dir;
	int ret;

	dir = lunar_stats_dir_get("core", "boost");
	if (!dir || lunar_stats_file_add(dir, &boost_stats))
		pr_warn("cannot create /sys/kernel/lunar/core/boost/stats\n");

	ret = register_trace_sched_process_exit(boost_exit, NULL);
	if (ret)
		pr_err("cannot register the exit probe: %d\n", ret);
	return 0;
}
device_initcall(lunar_boost_init);

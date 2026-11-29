// SPDX-License-Identifier: GPL-2.0
/*
 * Task and process context of the lunar core.
 *
 * Facts, kept in the extension areas of core/ext:
 *
 *  - task area, one u32: bits 0-2 the thread's cpuset group, bit 3 valid,
 *    bit 4 the name is RenderThread, bit 5 the name is surfaceflinger,
 *    bits 6-8 the render-chain hints (bit 6 + enum lunar_ctx_hint), bit 9
 *    kept for a later hint source. Every kind of writer changes only its
 *    own bits, with cmpxchg loops or single-bit atomics.
 *  - process area: the process's cpuset group, when it entered and left
 *    top-app, and when its cgroup v2 freezer reported it frozen. group and
 *    the two top-app times are written only by the attach probe, under
 *    cgroup_mutex, inside a sequence count; readers wait out a write and
 *    retry, at most CTX_PROC_TRIES times. The group word also records
 *    whether the process last left top-app with the display off or going
 *    off, and the wake count of the display at that time (see
 *    ctx_recent()).
 *
 * Sources: android_vh_cgroup_attach (cpuset migration on the v1
 * hierarchy, by the name of the level-1 ancestor), task_newtask (new
 * threads and processes, which only fill a group that attach has not
 * written yet), task_rename, cgroup_notify_frozen and sched_process_exit;
 * hints come from other features through lunar_ctx_hint_set(), one
 * claimed source per hint.
 * The last two are not exported, which is one reason this is built in.
 *
 * The process that entered top-app last and is still there is reported to
 * core/state as the top_app provider "cgroup". A separate table keeps the
 * visible processes, top-app and foreground_window, for
 * lunar_ctx_visible() and /sys/kernel/lunar/core/ctx/visible.
 */

#define pr_fmt(fmt) "lunar: ctx: " fmt

#include <linux/atomic.h>
#include <linux/cgroup.h>
#include <linux/cred.h>
#include <linux/init.h>
#include <linux/math64.h>
#include <linux/pid.h>
#include <linux/processor.h>
#include <linux/rcupdate.h>
#include <linux/sched.h>
#include <linux/seqlock.h>
#include <linux/sched/signal.h>
#include <linux/sched/task.h>
#include <linux/spinlock.h>
#include <linux/string.h>
#include <linux/sysfs.h>
#include <linux/timekeeping.h>
#include <linux/tracepoint.h>
#include <linux/uidgid.h>
#include <linux/version.h>
#include <trace/events/cgroup.h>
#include <trace/events/sched.h>
#include <trace/events/task.h>
#include <trace/hooks/cgroup.h>
#include <lunar/ctx.h>
#include <lunar/ctx_test.h>
#include <lunar/ext.h>
#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
#include <lunar/state.h>
#endif
#include <lunar/stats.h>

#define CREATE_TRACE_POINTS
#include "lunar_ctx_trace.h"

#define CTX_GROUP_MASK 0x7U
#define CTX_VALID BIT(3)
#define CTX_GROUP_BITS (CTX_GROUP_MASK | CTX_VALID)
#define CTX_NAME_RENDER BIT(4)
#define CTX_NAME_SF BIT(5)
#define CTX_NAME_BITS (CTX_NAME_RENDER | CTX_NAME_SF)
/* One bit per hint. Bit 9 is kept for a later source. */
#define CTX_HINT_SHIFT 6
#define CTX_HINT_BITS (((1U << LUNAR_CTX_NR_HINTS) - 1) << CTX_HINT_SHIFT)
static_assert(CTX_HINT_SHIFT + LUNAR_CTX_NR_HINTS <= 10);
static_assert(LUNAR_CTX_GROUP_FOREGROUND_WINDOW <= CTX_GROUP_MASK);

/*
 * Process group word only: the process last left top-app while the display
 * was off or dozing (raw and stable value), or while only the raw value was
 * (the stable value follows after its debounce, unless the raw value goes
 * back first), and the display wake count then.
 */
#define CTX_LEFT_ASLEEP BIT(4)
#define CTX_LEFT_RAW_OFF BIT(5)
#define CTX_WAKE_SHIFT 8
#define CTX_WAKE_MASK (U32_MAX >> CTX_WAKE_SHIFT)
/*
 * A process that left top-app this long before the display went off still
 * left because of it: Android may move it out before the panel reports.
 */
#define CTX_SLEEP_SLACK_MS 3000
/* The same after a raw off: plus the longest display settle_ms of core/state. */
#define CTX_RAW_SLACK_MS (10000 + CTX_SLEEP_SLACK_MS)

/* AID_USER_OFFSET and AID_APP_START of Android. */
#define CTX_USER_OFFSET 100000
#define CTX_APP_START 10000

#define CTX_MAP_SIZE 8
#define CTX_TOP_SIZE 4
#define CTX_NAME_LEN 32
/* A write is a few stores with interrupts off; this outlasts it. */
#define CTX_PROC_TRIES 64

enum {
	CTX_KIND_TASK_GROUP = 1,
	CTX_KIND_PROC_GROUP = 2,
	CTX_KIND_TOP_ENTER = 3,
	CTX_KIND_TOP_LEAVE = 4,
	CTX_KIND_FROZEN = 5,
	CTX_KIND_THAWED = 6,
	CTX_KIND_NAME = 7,
	CTX_KIND_HINT = 8,
};

struct ctx_task {
	atomic_t flags;
};

struct ctx_proc {
	atomic_t seq;
	atomic_t group;
	atomic_t top_enter_ms;
	atomic_t top_leave_ms;
	atomic_t frozen_ms;
};

/* The lines of /sys/kernel/lunar/core/ctx/stats, in this order; only append. */
enum {
	CTX_STAT_ATTACH_CALLS,
	CTX_STAT_ATTACH_TASKS,
	CTX_STAT_ATTACH_V2_SKIPPED,
	CTX_STAT_GROUP_CHANGES,
	CTX_STAT_TOP_ENTER,
	CTX_STAT_TOP_LEAVE,
	CTX_STAT_NEWTASK_CALLS,
	CTX_STAT_NEWTASK_SLOW,
	CTX_STAT_RENAME_CALLS,
	CTX_STAT_NAME_CHANGES,
	CTX_STAT_FROZEN_CALLS,
	CTX_STAT_FROZEN_RESOLVED,
	CTX_STAT_FROZEN_UNRESOLVED,
	CTX_STAT_EXIT_CALLS,
	CTX_STAT_TOP_APP_CHANGES,
	CTX_STAT_ATTACH_NS,
	CTX_STAT_ATTACH_TIMED,
	CTX_STAT_NEWTASK_NS,
	CTX_STAT_NEWTASK_TIMED,
	CTX_STAT_RENAME_NS,
	CTX_STAT_RENAME_TIMED,
	CTX_STAT_FROZEN_NS,
	CTX_STAT_FROZEN_TIMED,
	CTX_STAT_EXIT_NS,
	CTX_STAT_EXIT_TIMED,
	CTX_STAT_FROZEN_SKIPPED,
	CTX_STAT_PROC_RETRY_EXHAUSTED,
	CTX_STAT_TOP_APP_EVICTED,
	CTX_STAT_HINT_CALLS,
	CTX_STAT_HINT_SETS,
	CTX_STAT_HINT_CLEARS,
	CTX_STAT_HINT_CLEAR_ALLS,
	CTX_STAT_VISIBLE_ENTER,
	CTX_STAT_VISIBLE_LEAVE,
	CTX_STAT_VISIBLE_EVICTED,
	CTX_STAT_TOP_LEAVE_ASLEEP,
	CTX_NR_STATS,
};

static const char *const ctx_stat_names[CTX_NR_STATS] = {
	"attach_calls",	     "attach_tasks",	"attach_v2_skipped",
	"group_changes",     "top_enter",	"top_leave",
	"newtask_calls",     "newtask_slow",	"rename_calls",
	"name_changes",	     "frozen_calls",	"frozen_resolved",
	"frozen_unresolved", "exit_calls",	"top_app_changes",
	"attach_ns",	     "attach_timed",	"newtask_ns",
	"newtask_timed",     "rename_ns",	"rename_timed",
	"frozen_ns",	     "frozen_timed",	"exit_ns",
	"exit_timed",	     "frozen_skipped",	"proc_retry_exhausted",
	"top_app_evicted",   "hint_calls",	"hint_sets",
	"hint_clears",	     "hint_clear_alls", "visible_enter",
	"visible_leave",     "visible_evicted", "top_leave_asleep",
};

static DEFINE_PER_CPU(u64[CTX_NR_STATS], ctx_stat_values);

static struct lunar_stats_file ctx_stats = {
	.names = ctx_stat_names,
	.nr = CTX_NR_STATS,
	.values = (u64 __percpu *)&ctx_stat_values,
};

static inline void ctx_inc(unsigned int idx)
{
	lunar_stats_inc(&ctx_stats, idx);
}

/* cgroup id -> group cache for task_newtask; written under cgroup_mutex. */
static atomic64_t ctx_map[CTX_MAP_SIZE];
static unsigned int ctx_map_next;

struct ctx_top {
	pid_t tgid;
	uid_t uid;
};

/* Processes that entered top-app, oldest first; the last one is the head. */
static DEFINE_SPINLOCK(ctx_top_lock);
static struct ctx_top ctx_top[CTX_TOP_SIZE];
static unsigned int ctx_top_nr;

/*
 * Visible processes, least recently changed first. A leaf lock: nothing is
 * called under it, so lunar_ctx_visible() works under scheduler locks.
 */
static DEFINE_RAW_SPINLOCK(ctx_vis_lock);
static struct lunar_ctx_visible ctx_vis[LUNAR_CTX_VISIBLE_MAX];
static unsigned int ctx_vis_nr;

#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
static struct lunar_state_provider ctx_top_provider = {
	.name = "cgroup",
	.priority = LUNAR_STATE_PRIO_GENERIC,
};

enum {
	CTX_DISP_UNKNOWN,
	CTX_DISP_ASLEEP,
	CTX_DISP_AWAKE,
};

/*
 * The stable display state as core/ctx saw it last (state), the last
 * known one (known, never CTX_DISP_UNKNOWN once set), and with the times on
 * the clock of lunar_ctx_now_ms(): how often it went on (wake), when it
 * last went on and last went off, and when it went off before the last
 * wake (0 = never). Changes through unknown count only between known
 * states. Written by the display subscriber, and once by init unless an
 * event came first (events), under ctx_disp_lock with interrupts off; read
 * through seq.
 */
struct ctx_disp {
	u32 state;
	u32 known;
	u32 wake;
	u32 wake_ms;
	u32 sleep_ms;
	u32 woke_sleep_ms;
	bool events;
};

static DEFINE_SPINLOCK(ctx_disp_lock);
static seqcount_t ctx_disp_seq = SEQCNT_ZERO(ctx_disp_seq);
static struct ctx_disp ctx_disp;
#endif

static u32 ctx_now_offset;

static struct ctx_task *ctx_task(const struct task_struct *p)
{
	return lunar_task_ext(p, struct ctx_task);
}

static struct ctx_proc *ctx_proc(const struct task_struct *p)
{
	return lunar_proc_ext(p, struct ctx_proc);
}

u32 lunar_ctx_now_ms(void)
{
	u32 ms = div_u64(ktime_get_boot_fast_ns(), NSEC_PER_MSEC);

	if (IS_ENABLED(CONFIG_LUNAR_CORE_CTX_TEST_HOOKS))
		ms += READ_ONCE(ctx_now_offset);
	return ms ?: 1;
}

static enum lunar_ctx_group ctx_group_of_name(const char *name)
{
	if (!strcmp(name, "top-app"))
		return LUNAR_CTX_GROUP_TOP_APP;
	if (!strcmp(name, "foreground"))
		return LUNAR_CTX_GROUP_FOREGROUND;
	if (!strcmp(name, "background"))
		return LUNAR_CTX_GROUP_BACKGROUND;
	if (!strcmp(name, "system-background"))
		return LUNAR_CTX_GROUP_SYSTEM_BACKGROUND;
	if (!strcmp(name, "restricted"))
		return LUNAR_CTX_GROUP_RESTRICTED;
	if (!strcmp(name, "foreground_window"))
		return LUNAR_CTX_GROUP_FOREGROUND_WINDOW;
	return LUNAR_CTX_GROUP_OTHER;
}

/* The group of a cpuset cgroup: the name of its level-1 ancestor. */
static enum lunar_ctx_group ctx_group_of_cgroup(struct cgroup *cgrp)
{
	struct cgroup *top = cgroup_ancestor(cgrp, 1);
	char name[CTX_NAME_LEN];

	if (!top || cgroup_name(top, name, sizeof(name)) < 0)
		return LUNAR_CTX_GROUP_OTHER;
	return ctx_group_of_name(name);
}

static int ctx_map_find(u64 id)
{
	int i;

	for (i = 0; i < CTX_MAP_SIZE; i++) {
		s64 v = atomic64_read(&ctx_map[i]);

		if ((v & CTX_VALID) && (u64)v >> 4 == id)
			return (int)(v & CTX_GROUP_MASK);
	}
	return -1;
}

/* Caches the group of a cgroup; cgroup_mutex held. */
static void ctx_map_store(u64 id, enum lunar_ctx_group g)
{
	if (ctx_map_find(id) == g)
		return;
	atomic64_set(&ctx_map[ctx_map_next], (s64)(id << 4 | CTX_VALID | g));
	ctx_map_next = (ctx_map_next + 1) % CTX_MAP_SIZE;
}

static u32 ctx_name_bits(const char *comm)
{
	size_t len = strnlen(comm, TASK_COMM_LEN - 1);

	if (len == 12 && !memcmp(comm, "RenderThread", 12))
		return CTX_NAME_RENDER;
	if (len == 14 && !memcmp(comm, "surfaceflinger", 14))
		return CTX_NAME_SF;
	return 0;
}

/* Replaces the bits in mask of p's task area; returns the old word. */
static u32 ctx_task_set(struct task_struct *p, u32 mask, u32 bits)
{
	atomic_t *flags = &ctx_task(p)->flags;
	int old = atomic_read(flags);

	while (!atomic_try_cmpxchg(flags, &old, (old & ~mask) | bits))
		;
	return old;
}

/* Top-app table; ctx_top_lock held. Reports the head to core/state. */
static void ctx_top_report(void)
{
#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
	u64 value = LUNAR_TOP_APP_NONE;

	if (ctx_top_nr) {
		struct ctx_top *t = &ctx_top[ctx_top_nr - 1];

		value = (u64)(u32)t->tgid | (u64)(t->uid & 0x7fffffff) << 32;
	}
	lunar_state_report(&ctx_top_provider, value);
#endif
	ctx_inc(CTX_STAT_TOP_APP_CHANGES);
}

static void ctx_top_remove_at(unsigned int i)
{
	memmove(&ctx_top[i], &ctx_top[i + 1],
		(ctx_top_nr - i - 1) * sizeof(ctx_top[0]));
	ctx_top_nr--;
}

static void ctx_top_enter(struct task_struct *leader)
{
	pid_t tgid = leader->tgid;
	uid_t uid = from_kuid_munged(&init_user_ns, task_uid(leader));
	unsigned long flags;
	unsigned int i;

	spin_lock_irqsave(&ctx_top_lock, flags);
	for (i = 0; i < ctx_top_nr; i++)
		if (ctx_top[i].tgid == tgid)
			break;
	if (i < ctx_top_nr) {
		ctx_top_remove_at(i);
	} else if (ctx_top_nr == CTX_TOP_SIZE) {
		ctx_top_remove_at(0);
		ctx_inc(CTX_STAT_TOP_APP_EVICTED);
	}
	ctx_top[ctx_top_nr++] = (struct ctx_top){ .tgid = tgid, .uid = uid };
	ctx_top_report();
	spin_unlock_irqrestore(&ctx_top_lock, flags);
}

static void ctx_top_leave(pid_t tgid)
{
	unsigned long flags;
	unsigned int i;
	bool head;

	spin_lock_irqsave(&ctx_top_lock, flags);
	for (i = 0; i < ctx_top_nr; i++) {
		if (ctx_top[i].tgid != tgid)
			continue;
		head = i == ctx_top_nr - 1;
		ctx_top_remove_at(i);
		if (head)
			ctx_top_report();
		break;
	}
	spin_unlock_irqrestore(&ctx_top_lock, flags);
}

static void ctx_vis_remove_at(unsigned int i)
{
	memmove(&ctx_vis[i], &ctx_vis[i + 1],
		(ctx_vis_nr - i - 1) * sizeof(ctx_vis[0]));
	ctx_vis_nr--;
}

static int ctx_vis_find(pid_t tgid)
{
	unsigned int i;

	for (i = 0; i < ctx_vis_nr; i++)
		if (ctx_vis[i].tgid == tgid)
			return i;
	return -1;
}

/*
 * p's process became visible as flag, or moved between top-app and
 * foreground_window; it goes to the tail. A full table drops its least
 * recently changed entry that is not top-app, or else its oldest.
 */
static void ctx_vis_enter(struct task_struct *p, u8 flag, u32 now)
{
	struct lunar_ctx_visible e = {
		.tgid = p->tgid,
		.uid = from_kuid_munged(&init_user_ns,
					task_uid(p->group_leader)),
		.since_ms = now,
		.flags = flag,
		.display = LUNAR_CTX_DISPLAY_UNKNOWN,
	};
	unsigned long flags;
	unsigned int i;
	int at;

	raw_spin_lock_irqsave(&ctx_vis_lock, flags);
	/* The last thread exited: its exit already removed the entry. */
	if (!atomic_read(&p->signal->live))
		goto out;
	at = ctx_vis_find(e.tgid);
	if (at >= 0) {
		e.since_ms = ctx_vis[at].since_ms;
		e.display = ctx_vis[at].display;
		e.flags = (ctx_vis[at].flags & ~(LUNAR_CTX_VISIBLE_TOP |
						 LUNAR_CTX_VISIBLE_WINDOW)) |
			  flag;
		ctx_vis_remove_at(at);
	} else {
		if (ctx_vis_nr == LUNAR_CTX_VISIBLE_MAX) {
			for (i = 0; i < ctx_vis_nr; i++)
				if (!(ctx_vis[i].flags & LUNAR_CTX_VISIBLE_TOP))
					break;
			ctx_vis_remove_at(i < ctx_vis_nr ? i : 0);
			ctx_inc(CTX_STAT_VISIBLE_EVICTED);
		}
		ctx_inc(CTX_STAT_VISIBLE_ENTER);
	}
	ctx_vis[ctx_vis_nr++] = e;
out:
	raw_spin_unlock_irqrestore(&ctx_vis_lock, flags);
}

static void ctx_vis_leave(pid_t tgid)
{
	unsigned long flags;
	int at;

	raw_spin_lock_irqsave(&ctx_vis_lock, flags);
	at = ctx_vis_find(tgid);
	if (at >= 0) {
		ctx_vis_remove_at(at);
		ctx_inc(CTX_STAT_VISIBLE_LEAVE);
	}
	raw_spin_unlock_irqrestore(&ctx_vis_lock, flags);
}

static bool ctx_visible_group(u32 word)
{
	return (word & CTX_GROUP_BITS) ==
		       (CTX_VALID | LUNAR_CTX_GROUP_TOP_APP) ||
	       (word & CTX_GROUP_BITS) ==
		       (CTX_VALID | LUNAR_CTX_GROUP_FOREGROUND_WINDOW);
}

#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
/* A time of core/state (same clock, 0 = never) on the clock of core/ctx. */
static u32 ctx_ms_of_state(u32 ms)
{
	if (!ms)
		return 0;
	if (IS_ENABLED(CONFIG_LUNAR_CORE_CTX_TEST_HOOKS))
		ms += READ_ONCE(ctx_now_offset);
	return ms ?: 1;
}

/* Any context; false when no consistent copy was read. */
static bool ctx_disp_read(struct ctx_disp *out)
{
	unsigned int seq;
	int i;

	for (i = 0; i < CTX_PROC_TRIES; i++) {
		seq = raw_read_seqcount(&ctx_disp_seq);
		if (seq & 1) {
			cpu_relax();
			continue;
		}
		out->state = READ_ONCE(ctx_disp.state);
		out->known = READ_ONCE(ctx_disp.known);
		out->wake = READ_ONCE(ctx_disp.wake);
		out->wake_ms = READ_ONCE(ctx_disp.wake_ms);
		out->sleep_ms = READ_ONCE(ctx_disp.sleep_ms);
		out->woke_sleep_ms = READ_ONCE(ctx_disp.woke_sleep_ms);
		if (!read_seqcount_retry(&ctx_disp_seq, seq))
			return true;
	}
	return false;
}

/*
 * A stable display value that took effect at since_ms (core/state clock),
 * from an event, or from init (initial) when no event came before it.
 */
static void ctx_disp_apply(u64 value, u32 since_ms, bool initial)
{
	u32 at = ctx_ms_of_state(since_ms), state;
	unsigned long flags;

	if (value == LUNAR_STATE_UNKNOWN)
		state = CTX_DISP_UNKNOWN;
	else if (value == LUNAR_DISPLAY_ON)
		state = CTX_DISP_AWAKE;
	else
		state = CTX_DISP_ASLEEP;
	spin_lock_irqsave(&ctx_disp_lock, flags);
	if (initial && ctx_disp.events)
		goto out;
	if (!initial)
		ctx_disp.events = true;
	write_seqcount_begin(&ctx_disp_seq);
	WRITE_ONCE(ctx_disp.state, state);
	if (state == CTX_DISP_AWAKE && ctx_disp.known != CTX_DISP_AWAKE) {
		WRITE_ONCE(ctx_disp.wake, (ctx_disp.wake + 1) & CTX_WAKE_MASK);
		WRITE_ONCE(ctx_disp.wake_ms, at);
		WRITE_ONCE(ctx_disp.woke_sleep_ms, ctx_disp.sleep_ms);
	} else if (state == CTX_DISP_ASLEEP &&
		   ctx_disp.known != CTX_DISP_ASLEEP) {
		WRITE_ONCE(ctx_disp.sleep_ms, at);
	}
	if (state != CTX_DISP_UNKNOWN)
		WRITE_ONCE(ctx_disp.known, state);
	write_seqcount_end(&ctx_disp_seq);
out:
	spin_unlock_irqrestore(&ctx_disp_lock, flags);
}

static int ctx_disp_event(struct notifier_block *nb, unsigned long topic,
			  void *data)
{
	const struct lunar_state_event *ev = data;

	ctx_disp_apply(ev->value, ev->since_ms, false);
	return NOTIFY_DONE;
}

static struct notifier_block ctx_disp_nb = {
	.notifier_call = ctx_disp_event,
};

/*
 * The group word bits for a process that leaves top-app now: whether the
 * display is off or dozing, raw and stable, or only raw (a leave caused by
 * the display going off can beat the debounce), and the wake count.
 */
static u32 ctx_leave_bits(void)
{
	u64 raw = lunar_state_get_raw(LUNAR_STATE_DISPLAY);
	u64 stable = lunar_state_get(LUNAR_STATE_DISPLAY);
	struct ctx_disp d;
	u32 bits = 0;

	if (raw != LUNAR_STATE_UNKNOWN && raw != LUNAR_DISPLAY_ON) {
		if (stable != LUNAR_STATE_UNKNOWN && stable != LUNAR_DISPLAY_ON)
			bits |= CTX_LEFT_ASLEEP;
		else
			bits |= CTX_LEFT_RAW_OFF;
	}
	if (ctx_disp_read(&d))
		bits |= d.wake << CTX_WAKE_SHIFT;
	return bits;
}
#else
static u32 ctx_leave_bits(void)
{
	return 0;
}
#endif

/* Writes the process group of p's process; cgroup_mutex held. */
static void ctx_proc_attach(struct task_struct *p, enum lunar_ctx_group g)
{
	const u32 top = CTX_VALID | LUNAR_CTX_GROUP_TOP_APP;
	struct ctx_proc *pc = ctx_proc(p);
	bool entered = false, left = false;
	u32 old, next, now, leave_bits = 0;
	unsigned long flags;
	int cur;

	now = lunar_ctx_now_ms();
	/* Only this probe changes a written word, so old is stable here. */
	if (g != LUNAR_CTX_GROUP_TOP_APP &&
	    (atomic_read(&pc->group) & CTX_GROUP_BITS) == top)
		leave_bits = ctx_leave_bits();
	local_irq_save(flags);
	atomic_inc(&pc->seq);
	/* Odd seq before the fields; pairs with the read barrier of readers. */
	smp_wmb();
	/* A loop only against the newtask path, which fills a zero word. */
	cur = atomic_read(&pc->group);
	do {
		old = cur;
		entered = false;
		left = false;
		if (g == LUNAR_CTX_GROUP_TOP_APP) {
			next = top;
			entered = (old & CTX_GROUP_BITS) != top;
		} else if ((old & CTX_GROUP_BITS) == top &&
			   atomic_read(&pc->top_enter_ms)) {
			next = CTX_VALID | g | leave_bits;
			left = true;
		} else {
			/* Moves between other groups keep the last leave. */
			next = CTX_VALID | g | (old & ~CTX_GROUP_BITS);
		}
	} while (!atomic_try_cmpxchg(&pc->group, &cur, next));
	if (entered)
		atomic_set(&pc->top_enter_ms, now);
	else if (left)
		atomic_set(&pc->top_leave_ms, now);
	/* The fields before the even seq. */
	smp_wmb();
	atomic_inc(&pc->seq);
	local_irq_restore(flags);

	if ((old & CTX_GROUP_BITS) != (CTX_VALID | g))
		trace_lunar_ctx_change(p, CTX_KIND_PROC_GROUP,
				       old & CTX_GROUP_MASK, g);
	if (entered) {
		ctx_inc(CTX_STAT_TOP_ENTER);
		trace_lunar_ctx_change(p, CTX_KIND_TOP_ENTER, 0, now);
		ctx_top_enter(p->group_leader);
	} else if (left) {
		ctx_inc(CTX_STAT_TOP_LEAVE);
		if (next & CTX_LEFT_ASLEEP)
			ctx_inc(CTX_STAT_TOP_LEAVE_ASLEEP);
		trace_lunar_ctx_change(p, CTX_KIND_TOP_LEAVE,
				       !!(next & CTX_LEFT_ASLEEP), now);
		ctx_top_leave(p->tgid);
	}

	if (ctx_visible_group(CTX_VALID | g)) {
		if ((old & CTX_GROUP_BITS) != (CTX_VALID | g))
			ctx_vis_enter(p,
				      g == LUNAR_CTX_GROUP_TOP_APP ?
					      LUNAR_CTX_VISIBLE_TOP :
					      LUNAR_CTX_VISIBLE_WINDOW,
				      now);
	} else if (ctx_visible_group(old)) {
		ctx_vis_leave(p->tgid);
	}
}

static void ctx_attach(void *data, struct cgroup_subsys *ss,
		       struct cgroup_taskset *tset)
{
	enum lunar_ctx_group g = LUNAR_CTX_GROUP_OTHER;
	struct cgroup_subsys_state *css;
	struct cgroup *last = NULL;
	struct task_struct *p;
	u64 start;

	if (ss->id != cpuset_cgrp_id)
		return;
	start = lunar_stats_timed_start();
	ctx_inc(CTX_STAT_ATTACH_CALLS);

	cgroup_taskset_for_each(p, css, tset) {
		struct cgroup *cgrp = css->cgroup;
		u32 old;

		if (cgrp->root == &cgrp_dfl_root) {
			ctx_inc(CTX_STAT_ATTACH_V2_SKIPPED);
			break;
		}
		ctx_inc(CTX_STAT_ATTACH_TASKS);
		/* Names do not change under cgroup_mutex; usually one target. */
		if (cgrp != last) {
			g = ctx_group_of_cgroup(cgrp);
			ctx_map_store(cgroup_id(cgrp), g);
			last = cgrp;
		}

		old = ctx_task_set(p, CTX_GROUP_BITS, CTX_VALID | g);
		if ((old & CTX_GROUP_BITS) != (CTX_VALID | g)) {
			ctx_inc(CTX_STAT_GROUP_CHANGES);
			trace_lunar_ctx_change(p, CTX_KIND_TASK_GROUP,
					       old & CTX_GROUP_MASK, g);
		}

		/*
		 * The leader writes the process group; when it is exiting,
		 * the migration skips it, so any thread of the process does
		 * (all write the same value).
		 */
		if (thread_group_leader(p) ||
		    (READ_ONCE(p->group_leader->flags) & PF_EXITING))
			ctx_proc_attach(p, g);
	}
	lunar_stats_timed_end(&ctx_stats, CTX_STAT_ATTACH_NS, start);
}

/* The newtask write path: fills only what attach has not written yet. */
static void ctx_seed(struct task_struct *p, enum lunar_ctx_group g)
{
	atomic_t *flags = &ctx_task(p)->flags;
	int old = atomic_read(flags);
	u32 bits;

	do {
		if (old & CTX_VALID)
			break;
	} while (!atomic_try_cmpxchg(flags, &old,
				     (old & ~CTX_GROUP_BITS) | CTX_VALID | g));

	bits = ctx_name_bits(p->comm);
	if (bits)
		atomic_or(bits, flags);

	if (p->pid == p->tgid)
		atomic_cmpxchg(&ctx_proc(p)->group, 0, CTX_VALID | g);
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
static void ctx_newtask(void *data, struct task_struct *p, u64 clone_flags)
#else
static void ctx_newtask(void *data, struct task_struct *p,
			unsigned long clone_flags)
#endif
{
	u64 start = lunar_stats_timed_start();
	enum lunar_ctx_group g = LUNAR_CTX_GROUP_OTHER;
	struct cgroup *cgrp;
	int cached;

	ctx_inc(CTX_STAT_NEWTASK_CALLS);
	rcu_read_lock();
	cgrp = task_css(p, cpuset_cgrp_id)->cgroup;
	if (cgrp->root == &cgrp_dfl_root) {
		rcu_read_unlock();
		goto out;
	}
	cached = ctx_map_find(cgroup_id(cgrp));
	if (cached >= 0) {
		g = cached;
	} else {
		ctx_inc(CTX_STAT_NEWTASK_SLOW);
		g = ctx_group_of_cgroup(cgrp);
	}
	rcu_read_unlock();
	ctx_seed(p, g);
out:
	lunar_stats_timed_end(&ctx_stats, CTX_STAT_NEWTASK_NS, start);
}

static void ctx_rename(void *data, struct task_struct *p, const char *comm)
{
	u64 start = lunar_stats_timed_start();
	u32 bits = ctx_name_bits(comm), old;

	ctx_inc(CTX_STAT_RENAME_CALLS);
	old = ctx_task_set(p, CTX_NAME_BITS, bits);
	if ((old & CTX_NAME_BITS) != bits) {
		ctx_inc(CTX_STAT_NAME_CHANGES);
		trace_lunar_ctx_change(p, CTX_KIND_NAME,
				       (old & CTX_NAME_BITS) >> 4, bits >> 4);
	}
	lunar_stats_timed_end(&ctx_stats, CTX_STAT_RENAME_NS, start);
}

/* The pid of a "pid_<N>" last path component, or -1. */
static int ctx_frozen_pid(const char *path)
{
	const char *last = strrchr(path, '/');
	int pid;

	last = last ? last + 1 : path;
	if (strncmp(last, "pid_", 4) || !last[4])
		return -1;
	if (kstrtoint(last + 4, 10, &pid) || pid <= 0)
		return -1;
	return pid;
}

static void ctx_frozen(void *data, struct cgroup *cgrp, const char *path,
		       int val)
{
	u64 start = lunar_stats_timed_start();
	struct task_struct *p;
	struct ctx_proc *pc;
	int nr;
	u32 old, now;

	ctx_inc(CTX_STAT_FROZEN_CALLS);
	nr = path ? ctx_frozen_pid(path) : -1;
	if (nr < 0) {
		ctx_inc(CTX_STAT_FROZEN_SKIPPED);
		goto out;
	}

	rcu_read_lock();
	p = pid_task(find_pid_ns(nr, &init_pid_ns), PIDTYPE_TGID);
	if (!p || task_dfl_cgroup(p) != cgrp) {
		rcu_read_unlock();
		ctx_inc(CTX_STAT_FROZEN_UNRESOLVED);
		goto out;
	}
	ctx_inc(CTX_STAT_FROZEN_RESOLVED);
	pc = ctx_proc(p);
	if (val) {
		now = lunar_ctx_now_ms();
		/* cgroup_freeze() reports an unchanged state again. */
		if (!atomic_cmpxchg(&pc->frozen_ms, 0, now))
			trace_lunar_ctx_change(p, CTX_KIND_FROZEN, 0, now);
	} else {
		old = atomic_xchg(&pc->frozen_ms, 0);
		if (old)
			trace_lunar_ctx_change(p, CTX_KIND_THAWED, old, 0);
	}
	rcu_read_unlock();
out:
	lunar_stats_timed_end(&ctx_stats, CTX_STAT_FROZEN_NS, start);
}

#if LINUX_VERSION_CODE >= KERNEL_VERSION(6, 18, 0)
static void ctx_exit(void *data, struct task_struct *p, bool group_dead)
#else
static void ctx_exit(void *data, struct task_struct *p)
#endif
{
	u64 start = lunar_stats_timed_start();
#if LINUX_VERSION_CODE < KERNEL_VERSION(6, 18, 0)
	/* do_exit() decremented live before this tracepoint. */
	bool group_dead = !atomic_read(&p->signal->live);
#endif

	ctx_inc(CTX_STAT_EXIT_CALLS);
	/*
	 * Under the lock: a lockless look at the table can miss an entry
	 * that another CPU is moving. Idempotent: two last threads may both
	 * get here.
	 */
	if (group_dead) {
		ctx_top_leave(p->tgid);
		ctx_vis_leave(p->tgid);
	}
	lunar_stats_timed_end(&ctx_stats, CTX_STAT_EXIT_NS, start);
}

enum lunar_ctx_group lunar_ctx_group(const struct task_struct *p)
{
	u32 flags = atomic_read(&ctx_task(p)->flags);

	if (!(flags & CTX_VALID))
		return LUNAR_CTX_GROUP_UNKNOWN;
	return flags & CTX_GROUP_MASK;
}

bool lunar_ctx_render(const struct task_struct *p)
{
	return atomic_read(&ctx_task(p)->flags) &
	       (CTX_NAME_RENDER | CTX_HINT_BITS);
}

u32 lunar_ctx_hints(const struct task_struct *p)
{
	return (atomic_read(&ctx_task(p)->flags) & CTX_HINT_BITS) >>
	       CTX_HINT_SHIFT;
}

/*
 * The source that holds the claim of each hint, NULL while none does, and
 * &ctx_hint_releasing while lunar_ctx_hint_release() clears the hint.
 */
static const void *ctx_hint_owner[LUNAR_CTX_NR_HINTS];
static const char ctx_hint_releasing;

/* Counts and traces a hint bit that changed; old is the old task word. */
static void ctx_hint_changed(struct task_struct *p, u32 old, u32 bit, bool on)
{
	u32 next = on ? old | bit : old & ~bit;

	ctx_inc(on ? CTX_STAT_HINT_SETS : CTX_STAT_HINT_CLEARS);
	trace_lunar_ctx_change(p, CTX_KIND_HINT,
			       (old & CTX_HINT_BITS) >> CTX_HINT_SHIFT,
			       (next & CTX_HINT_BITS) >> CTX_HINT_SHIFT);
}

int lunar_ctx_hint_claim(enum lunar_ctx_hint h, const void *owner)
{
	if (WARN_ON_ONCE((unsigned int)h >= LUNAR_CTX_NR_HINTS || !owner ||
			 owner == &ctx_hint_releasing))
		return -EINVAL;
	if (cmpxchg(&ctx_hint_owner[h], NULL, owner))
		return -EBUSY;
	return 0;
}

void lunar_ctx_hint_set(struct task_struct *p, enum lunar_ctx_hint h,
			const void *owner, bool on)
{
	atomic_t *flags = &ctx_task(p)->flags;
	u32 bit, old;

	if (WARN_ON_ONCE((unsigned int)h >= LUNAR_CTX_NR_HINTS))
		return;
	/* lunar_ctx_hint_release() waits for this section to end. */
	rcu_read_lock();
	if (!owner || READ_ONCE(ctx_hint_owner[h]) != owner)
		goto out;
	bit = BIT(CTX_HINT_SHIFT + h);
	ctx_inc(CTX_STAT_HINT_CALLS);
	/* Only this bit: attach, rename and the other hints keep theirs. */
	if (on)
		old = atomic_fetch_or(bit, flags);
	else
		old = atomic_fetch_andnot(bit, flags);
	if (!!(old & bit) != on)
		ctx_hint_changed(p, old, bit, on);
out:
	rcu_read_unlock();
}

void lunar_ctx_hint_release(enum lunar_ctx_hint h, const void *owner)
{
	struct task_struct *g, *p;
	u32 bit, old;

	might_sleep();
	if (WARN_ON_ONCE((unsigned int)h >= LUNAR_CTX_NR_HINTS || !owner))
		return;
	/* From here on, owner's setters do nothing and nobody can claim h. */
	if (WARN_ON_ONCE(cmpxchg(&ctx_hint_owner[h], owner,
				 &ctx_hint_releasing) != owner))
		return;
	bit = BIT(CTX_HINT_SHIFT + h);
	/*
	 * A setter that still saw owner holding the claim does so inside an
	 * RCU read-side section; let those finish first.
	 */
	synchronize_rcu();
	/* Not RCU alone: an exec that swaps the leader could hide a thread. */
	read_lock(&tasklist_lock);
	for_each_process_thread(g, p) {
		atomic_t *flags = &ctx_task(p)->flags;

		if (!(atomic_read(flags) & bit))
			continue;
		old = atomic_fetch_andnot(bit, flags);
		if (old & bit)
			ctx_hint_changed(p, old, bit, false);
	}
	read_unlock(&tasklist_lock);
	ctx_inc(CTX_STAT_HINT_CLEAR_ALLS);
	/* The clears above are visible before the next owner's sets. */
	smp_store_release(&ctx_hint_owner[h], NULL);
}

bool lunar_ctx_frozen(const struct task_struct *p)
{
	struct cgroup *cgrp;
	bool frozen;

	if (p->flags & PF_KTHREAD)
		return false;
	rcu_read_lock();
	cgrp = task_dfl_cgroup((struct task_struct *)p);
	frozen = test_bit(CGRP_FREEZE, &cgrp->flags) ||
		 test_bit(CGRP_FROZEN, &cgrp->flags);
	rcu_read_unlock();
	return frozen;
}

/* lunar_ctx_proc(), and the raw group word in *word (0 on failure). */
static void ctx_proc_read(const struct task_struct *p,
			  struct lunar_ctx_proc *out, u32 *word)
{
	struct ctx_proc *pc = ctx_proc(p);
	u32 seq, group, enter, leave;
	int i;

	for (i = 0; i < CTX_PROC_TRIES; i++) {
		seq = atomic_read_acquire(&pc->seq);
		if (seq & 1) {
			cpu_relax();
			continue;
		}
		group = atomic_read(&pc->group);
		enter = atomic_read(&pc->top_enter_ms);
		leave = atomic_read(&pc->top_leave_ms);
		/* The fields before seq again; pairs with the writer's. */
		smp_rmb();
		if (atomic_read(&pc->seq) != seq)
			continue;
		out->group = group & CTX_VALID ? group & CTX_GROUP_MASK :
						 LUNAR_CTX_GROUP_UNKNOWN;
		out->top_enter_ms = enter;
		out->top_leave_ms = leave;
		/*
		 * A process moved out of a frozen cgroup gets no thaw
		 * notification; the time only holds while it is frozen.
		 */
		out->frozen_ms = atomic_read(&pc->frozen_ms);
		if (out->frozen_ms && !lunar_ctx_frozen(p))
			out->frozen_ms = 0;
		*word = group;
		return;
	}
	ctx_inc(CTX_STAT_PROC_RETRY_EXHAUSTED);
	*out = (struct lunar_ctx_proc){ .group = LUNAR_CTX_GROUP_UNKNOWN };
	*word = 0;
}

void lunar_ctx_proc(const struct task_struct *p, struct lunar_ctx_proc *out)
{
	u32 word;

	ctx_proc_read(p, out, &word);
}

/*
 * Whether a process that is not in top-app counts as recently there: it
 * left within LUNAR_CTX_RECENT_DEFAULT_S. A process that left because the
 * display went off (off at the leave, or the stable display went off within
 * CTX_SLEEP_SLACK_MS after it, CTX_RAW_SLACK_MS when the raw value was off
 * then) stays recent while the display stays off and for
 * LUNAR_CTX_RECENT_DEFAULT_S after it next goes on. Later display cycles do
 * not count; without a known display state only the first rule holds.
 */
static bool ctx_recent(const struct lunar_ctx_proc *pc, u32 word)
{
	const u32 limit = LUNAR_CTX_RECENT_DEFAULT_S * 1000;
	u32 now = lunar_ctx_now_ms();
#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
	struct ctx_disp d;
	u32 wakes, off, slack;
	bool asleep;
#endif

	if (pc->group == LUNAR_CTX_GROUP_TOP_APP || !pc->top_leave_ms)
		return false;
#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
	if (ctx_disp_read(&d) && d.state != CTX_DISP_UNKNOWN) {
		/* Wakes since the leave; wrapping, like the times. */
		wakes = (d.wake - (word >> CTX_WAKE_SHIFT)) & CTX_WAKE_MASK;
		asleep = word & CTX_LEFT_ASLEEP;
		/*
		 * The first off after the leave: the current one before the
		 * next wake, the one before it after. An off before the leave
		 * wraps to a large difference.
		 */
		off = wakes ? d.woke_sleep_ms : d.sleep_ms;
		slack = word & CTX_LEFT_RAW_OFF ? CTX_RAW_SLACK_MS :
						  CTX_SLEEP_SLACK_MS;
		if (!asleep && wakes <= 1 && off &&
		    off - pc->top_leave_ms <= slack)
			asleep = true;
		if (asleep && wakes == 0 && d.state == CTX_DISP_ASLEEP)
			return true;
		if (asleep && wakes == 1)
			return now - d.wake_ms <= limit;
	}
#endif
	return now - pc->top_leave_ms <= limit;
}

enum lunar_ctx_tier lunar_ctx_tier(const struct task_struct *p)
{
	u32 flags = atomic_read(&ctx_task(p)->flags);
	bool main = p->pid == p->tgid, kthread = p->flags & PF_KTHREAD;
	enum lunar_ctx_group tg = lunar_ctx_group(p);
	struct lunar_ctx_proc pc;
	u32 app_id = 0, word;

	ctx_proc_read(p, &pc, &word);
	if (!kthread)
		app_id = from_kuid_munged(&init_user_ns, task_uid(p)) %
			 CTX_USER_OFFSET;

	if ((pc.group == LUNAR_CTX_GROUP_TOP_APP &&
	     (main || (flags & (CTX_NAME_RENDER | CTX_HINT_BITS)))) ||
	    (!kthread && main && (flags & CTX_NAME_SF) &&
	     app_id < CTX_APP_START))
		return LUNAR_CTX_TIER_CRITICAL;
	if (tg == LUNAR_CTX_GROUP_TOP_APP || tg == LUNAR_CTX_GROUP_FOREGROUND ||
	    tg == LUNAR_CTX_GROUP_FOREGROUND_WINDOW)
		return LUNAR_CTX_TIER_FOREGROUND;
	if (ctx_recent(&pc, word))
		return LUNAR_CTX_TIER_RECENT;
	if (kthread)
		return LUNAR_CTX_TIER_SYSTEM;
	if (lunar_ctx_frozen(p))
		return LUNAR_CTX_TIER_FROZEN;
	if (app_id >= CTX_APP_START)
		return LUNAR_CTX_TIER_BACKGROUND;
	return LUNAR_CTX_TIER_SYSTEM;
}

int lunar_ctx_visible(struct lunar_ctx_visible *out, int max)
{
	unsigned long flags;
	unsigned int n;

	if (max <= 0)
		return 0;
	raw_spin_lock_irqsave(&ctx_vis_lock, flags);
	n = min_t(unsigned int, ctx_vis_nr, max);
	memcpy(out, &ctx_vis[ctx_vis_nr - n], n * sizeof(*out));
	raw_spin_unlock_irqrestore(&ctx_vis_lock, flags);
	return n;
}

/* One line per visible process: "<display> <tgid> <uid> <flags> <since_ms>". */
static ssize_t visible_show(struct kobject *kobj, struct kobj_attribute *attr,
			    char *buf)
{
	struct lunar_ctx_visible v[LUNAR_CTX_VISIBLE_MAX];
	int n = lunar_ctx_visible(v, ARRAY_SIZE(v)), i, len = 0;

	for (i = 0; i < n; i++) {
		if (v[i].display == LUNAR_CTX_DISPLAY_UNKNOWN)
			len += sysfs_emit_at(buf, len, "- ");
		else
			len += sysfs_emit_at(buf, len, "%u ", v[i].display);
		len += sysfs_emit_at(buf, len, "%d %u %u %u\n", v[i].tgid,
				     v[i].uid, v[i].flags, v[i].since_ms);
	}
	return len;
}

static struct kobj_attribute ctx_visible_attr =
	__ATTR(visible, 0400, visible_show, NULL);

#if IS_ENABLED(CONFIG_LUNAR_CORE_CTX_TEST_HOOKS)
void lunar_ctx_test_seed(struct task_struct *p, enum lunar_ctx_group group)
{
	ctx_seed(p, group & CTX_GROUP_MASK);
}

void lunar_ctx_test_advance_ms(u32 ms)
{
	WRITE_ONCE(ctx_now_offset, READ_ONCE(ctx_now_offset) + ms);
}
#endif

static int __init lunar_ctx_init(void)
{
	struct lunar_stats_dir *dir;
	int ret;

	dir = lunar_stats_dir_get("core", "ctx");
	if (!dir || lunar_stats_file_add(dir, &ctx_stats))
		pr_warn("cannot create /sys/kernel/lunar/core/ctx/stats\n");
	if (dir && sysfs_create_file(lunar_stats_dir_kobj(dir),
				     &ctx_visible_attr.attr))
		pr_warn("cannot create /sys/kernel/lunar/core/ctx/visible\n");

#if IS_ENABLED(CONFIG_LUNAR_CORE_STATE)
	ret = lunar_state_provider_add(LUNAR_STATE_TOP_APP, &ctx_top_provider);
	if (ret)
		pr_warn("cannot provide top_app: %d\n", ret);
	/*
	 * Then the current value, unless an event came first: a change after
	 * the reads below comes as an event, which then wins.
	 */
	ret = lunar_state_register(LUNAR_STATE_DISPLAY, &ctx_disp_nb);
	if (ret) {
		pr_warn("cannot follow the display: %d\n", ret);
	} else {
		u32 since = lunar_state_since_ms(LUNAR_STATE_DISPLAY);

		ctx_disp_apply(lunar_state_get(LUNAR_STATE_DISPLAY), since,
			       true);
	}
#endif

	/* All probes or none: attach without exit would keep dead top apps. */
	ret = register_trace_android_vh_cgroup_attach(ctx_attach, NULL);
	if (ret)
		goto fail;
	ret = register_trace_task_newtask(ctx_newtask, NULL);
	if (ret)
		goto fail_attach;
	ret = register_trace_task_rename(ctx_rename, NULL);
	if (ret)
		goto fail_newtask;
	ret = register_trace_cgroup_notify_frozen(ctx_frozen, NULL);
	if (ret)
		goto fail_rename;
	ret = register_trace_sched_process_exit(ctx_exit, NULL);
	if (ret)
		goto fail_frozen;
	return 0;

fail_frozen:
	unregister_trace_cgroup_notify_frozen(ctx_frozen, NULL);
fail_rename:
	unregister_trace_task_rename(ctx_rename, NULL);
fail_newtask:
	unregister_trace_task_newtask(ctx_newtask, NULL);
fail_attach:
	unregister_trace_android_vh_cgroup_attach(ctx_attach, NULL);
	tracepoint_synchronize_unregister();
fail:
	pr_err("cannot register the probes: %d\n", ret);
	return 0;
}
device_initcall(lunar_ctx_init);

/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * Reports WALT boosts to core/boost: MVP list membership, the effective
 * sched_boost type and the input boost floor. Only a built-in WALT reports,
 * because core/boost is built in and exports nothing to modules; in every
 * other build the helpers compile to nothing.
 */
#ifndef LUNAR_SCHED_WALT_WALT_LUNAR_BOOST_H
#define LUNAR_SCHED_WALT_WALT_LUNAR_BOOST_H

#include <linux/bits.h>
#include <linux/types.h>

#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST) && !defined(MODULE)
#include <lunar/boost.h>
#endif

struct task_struct;

/* The OEM enqueue hook changed the MVP priority that WALT chose. */
#define WALT_LUNAR_BOOST_OEM_PRIO 0x200

/* p was inserted into an MVP list; walt_prio is WALT's own choice. */
static inline void walt_lunar_boost_mvp_grant(struct task_struct *p,
					      int mvp_prio, int walt_prio)
{
#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST) && !defined(MODULE)
	u32 reason = mvp_prio;

	if (mvp_prio != walt_prio)
		reason |= WALT_LUNAR_BOOST_OEM_PRIO;
	lunar_boost_grant(p, LUNAR_BOOST_MVP, reason);
#endif
}

/* p left its MVP list. */
static inline void walt_lunar_boost_mvp_drop(struct task_struct *p)
{
#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST) && !defined(MODULE)
	lunar_boost_drop(p, LUNAR_BOOST_MVP);
#endif
}

/* Records a change of the effective sched_boost type and returns the new one. */
static inline unsigned int walt_lunar_boost_sched_boost(unsigned int prev,
							unsigned int next)
{
#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST) && !defined(MODULE)
	if (next && next != prev)
		lunar_boost_global_grant(LUNAR_BOOST_SCHED_BOOST, next);
	else if (!next && prev)
		lunar_boost_global_drop(LUNAR_BOOST_SCHED_BOOST);
#endif
	return next;
}

/*
 * The input boost worker requested floor kHz as the highest per-CPU floor,
 * 0 for none. freq_qos_update_request() results are not checked, so this
 * is the requested floor, not necessarily the applied one.
 */
static inline void walt_lunar_boost_input(unsigned int floor)
{
#if IS_ENABLED(CONFIG_LUNAR_CORE_BOOST) && !defined(MODULE)
	if (floor)
		lunar_boost_global_grant(LUNAR_BOOST_INPUT, floor);
	else if (lunar_boost_globals() & BIT(LUNAR_BOOST_INPUT))
		lunar_boost_global_drop(LUNAR_BOOST_INPUT);
#endif
}

#endif /* LUNAR_SCHED_WALT_WALT_LUNAR_BOOST_H */

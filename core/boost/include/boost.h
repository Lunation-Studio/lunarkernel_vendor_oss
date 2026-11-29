/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Boost accounting of the lunar core: which mechanism boosts which task,
 * since when, and how often several of them hold the same task at once.
 * Sources report where a boost takes effect and where it ends; core/boost
 * only counts and traces, it changes no decision.
 */
#ifndef _LUNAR_BOOST_H
#define _LUNAR_BOOST_H

#include <linux/types.h>

struct task_struct;

/*
 * Per-task boost mechanisms. The numbers appear in the lunar_boost_grant
 * and lunar_boost_drop trace events and never change; new kinds are
 * appended.
 */
enum lunar_boost_kind {
	/*
	 * On a WALT MVP list. reason: mvp_prio; 0x100 promoted by perf_helper,
	 * 0x200 the OEM enqueue hook changed mvp_prio.
	 */
	LUNAR_BOOST_MVP = 0,
	/* On a vip_sched VIP list. reason: the VIP priority (s32 as u32). */
	LUNAR_BOOST_VIP = 1,
	/* RT policy set by os_cpu_qs. reason: QS event << 8 | RT priority. */
	LUNAR_BOOST_RT = 2,
	LUNAR_BOOST_NR_KINDS = 3,
};

/* System-wide boosts. Numbered apart from the per-task kinds. */
enum lunar_boost_global {
	/* WALT effective sched_boost type != 0. reason: the type. */
	LUNAR_BOOST_SCHED_BOOST = 0,
	/* WALT input boost floor applied. reason: highest floor in kHz. */
	LUNAR_BOOST_INPUT = 1,
	/* powersave boost mode with frequency caps lifted. reason: 1. */
	LUNAR_BOOST_POWERSAVE = 2,
	/* mi_game MIGT CPU frequency floor. reason: highest floor in kHz. */
	LUNAR_BOOST_GAME_FLOOR = 3,
	LUNAR_BOOST_NR_GLOBALS = 4,
};

/*
 * Any context. The caller holds a reference to p, is in an RCU read-side
 * section in which p is valid, or holds p's run-queue lock. Granting a
 * held kind again only records the new reason.
 */
void lunar_boost_grant(struct task_struct *p, enum lunar_boost_kind k,
		       u32 reason);
void lunar_boost_drop(struct task_struct *p, enum lunar_boost_kind k);
/* Bit k is set while kind k holds p. */
u32 lunar_boost_kinds(const struct task_struct *p);

/* Any context. */
void lunar_boost_global_grant(enum lunar_boost_global g, u32 reason);
void lunar_boost_global_drop(enum lunar_boost_global g);
/* Bit g is set while global boost g is held. */
u32 lunar_boost_globals(void);

/*
 * Process context, may sleep. Drops k on every task. Call it once the
 * source has stopped granting k, for example when it unloads.
 */
void lunar_boost_clear_all(enum lunar_boost_kind k);

#endif /* _LUNAR_BOOST_H */

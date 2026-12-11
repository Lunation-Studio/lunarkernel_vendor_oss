/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Shared by the objects of core/state: the counters of
 * /sys/kernel/lunar/core/state/stats and the charging source.
 */
#ifndef LUNAR_CORE_STATE_STATE_INTERNAL_H
#define LUNAR_CORE_STATE_STATE_INTERNAL_H

#include <lunar/stats.h>

/* The lines of the stats file, in this order; only append. */
enum lunar_state_stat {
	LUNAR_STATE_STAT_REPORTS,
	LUNAR_STATE_STAT_RAW_CHANGES,
	LUNAR_STATE_STAT_STABLE_CHANGES,
	LUNAR_STATE_STAT_NOTIFY_RUNS,
	LUNAR_STATE_STAT_SETTLE_REARMS,
	LUNAR_STATE_STAT_PROVIDER_ADDS,
	LUNAR_STATE_STAT_PROVIDER_REMOVES,
	LUNAR_STATE_STAT_SUPPLY_EVENTS,
	LUNAR_STATE_STAT_SUPPLY_QUERIES,
	LUNAR_STATE_STAT_SUPPLY_ERRORS,
	LUNAR_STATE_STAT_SUPPLY_NS,
	LUNAR_STATE_STAT_SUPPLY_TIMED,
	LUNAR_STATE_STAT_NOTIFY_NS,
	LUNAR_STATE_STAT_NOTIFY_TIMED,
	LUNAR_STATE_STAT_SUPPLY_GONE,
	LUNAR_STATE_STAT_SETTLE_RUNS,
	LUNAR_STATE_STAT_MASK_CHANGES,
	LUNAR_STATE_NR_STATS,
};

extern struct lunar_stats_file lunar_state_stats;

/* Registers the power_supply source of charging; process context. */
int lunar_state_supply_init(void);

#endif /* LUNAR_CORE_STATE_STATE_INTERNAL_H */

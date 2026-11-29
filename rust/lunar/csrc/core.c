// SPDX-License-Identifier: GPL-2.0
/*
 * Helpers for the facades of the lunar core features. The static key and
 * the inline functions of <lunar/stats.h> are not reachable from Rust; only
 * the nongeneric functions of lunar::core::stats call these, so modules never
 * reference them.
 */

#include <linux/sched/clock.h>
#include <linux/types.h>

#include "core.h"

#ifdef CONFIG_LUNAR_CORE_STATS
#include <lunar/stats.h>

u64 lunar_rust_helper_stats_timed_start(void)
{
	return lunar_stats_timed_start();
}

u64 lunar_rust_helper_stats_clock(void)
{
	return local_clock();
}
#endif

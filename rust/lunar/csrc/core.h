/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Helpers for the facades of the lunar core features (lunar::core::stats). Each
 * part exists only when its feature is configured, because the feature
 * installs its header only when it is selected.
 */
#ifndef _LUNAR_RUST_HELPERS_CORE_H
#define _LUNAR_RUST_HELPERS_CORE_H

#include <linux/types.h>

#ifdef CONFIG_LUNAR_CORE_STATS
/* Any context: lunar_stats_timed_start(), 0 while overhead timing is off. */
u64 lunar_rust_helper_stats_timed_start(void);
/* Any context: local_clock(). */
u64 lunar_rust_helper_stats_clock(void);
#endif

#endif /* _LUNAR_RUST_HELPERS_CORE_H */

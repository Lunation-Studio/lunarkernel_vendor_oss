/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Helpers for the facades of the lunar core features (lunar::core::stats). Each
 * part exists only when its feature is configured, because the feature
 * installs its header only when it is selected.
 */
#ifndef LUNAR_RUST_LUNAR_CSRC_CORE_H
#define LUNAR_RUST_LUNAR_CSRC_CORE_H

#include <linux/types.h>

#ifdef CONFIG_LUNAR_CORE_STATS
/* Any context: lunar_stats_timed_start(), 0 while overhead timing is off. */
u64 lunar_rust_helper_stats_timed_start(void);
/* Any context: local_clock(). */
u64 lunar_rust_helper_stats_clock(void);
#endif

#endif /* LUNAR_RUST_LUNAR_CSRC_CORE_H */

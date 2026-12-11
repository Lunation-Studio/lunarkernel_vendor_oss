/* SPDX-License-Identifier: GPL-2.0 */
/*
 * C half of the core coordination test that uses the C headers of
 * core/stats, core/state and core/ctx, for its Rust half.
 */
#ifndef LUNAR_TESTS_CORE_COORD_COORD_C_H
#define LUNAR_TESTS_CORE_COORD_COORD_C_H

#include <linux/types.h>

/*
 * Calls every function of the three headers once and creates
 * /proc/lunar_coord_boost; process context.
 */
int lunar_coord_c_init(void);
/* Events seen by the C subscriber of category. */
u64 lunar_coord_c_events(void);
/* lunar_ctx_test_seed() on thread tid; -ESRCH without it. */
int lunar_coord_c_seed(pid_t tid, u32 group);
/* lunar_ctx_test_advance_ms(). */
void lunar_coord_c_advance(u32 ms);

#endif /* LUNAR_TESTS_CORE_COORD_COORD_C_H */

/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Testing only: injection points of core/ctx, defined only with
 * CONFIG_LUNAR_CORE_CTX_TEST_HOOKS, which only test fixtures select.
 */
#ifndef _LUNAR_CTX_TEST_H
#define _LUNAR_CTX_TEST_H

#include <linux/types.h>
#include <lunar/ctx.h>

struct task_struct;

/* Testing only. Runs the task_newtask write path on p with this group. */
void lunar_ctx_test_seed(struct task_struct *p, enum lunar_ctx_group group);
/* Testing only. Adds ms to every later lunar_ctx_now_ms(). */
void lunar_ctx_test_advance_ms(u32 ms);

#endif /* _LUNAR_CTX_TEST_H */
